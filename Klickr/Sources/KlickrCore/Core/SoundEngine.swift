import Foundation
import AVFoundation
import AudioToolbox
import Combine
import CoreAudio

public final class SoundEngine: ObservableObject, @unchecked Sendable {
    public static let shared = SoundEngine()

    @Published public private(set) var latestLoadError: String? = nil

    private static let voiceCount = 16
    private static let maxBufferDurationSeconds: Double = 10.0
    private static let minSupportedSampleRate: Double = 8_000
    private static let maxSupportedSampleRate: Double = 192_000
    private static let maxSupportedChannels: AVAudioChannelCount = 8
    private static let maxSupportedFrames: AVAudioFramePosition = 2_880_000
    private static let masterHeadroomVolume: Float = 0.82 // ~-1.7 dB headroom before PeakLimiter
    private static let previewPressGainScale: Float = 0.72
    private static let previewReleaseGainScale: Float = 0.85
    private static let previewReleaseDelaySeconds: TimeInterval = 0.09
    private static let maxReverbMix: Double = 0.25
    private static let maxPreviewCacheEntries = 8
    /// Queued clicks older than this are dropped instead of arriving late.
    public static let maxQueuedPlaybackAgeSeconds: TimeInterval = 0.080
    private static let restartCooldownSeconds: TimeInterval = 1.5
    private static let maxAutoRestartAttempts = 5

    private struct MixState: Sendable {
        var toneBalance: Double = 0.0
        var reverbMix: Double = 0.0
    }

    private struct BufferKey: Hashable, Sendable {
        let group: KeyGroup
        let phase: KeyPhase
    }

    private struct RoundRobinState {
        var nextIndex: Int = 0
        var lastIndex: Int = -1
    }

    private final class LoadedPack {
        let id: String
        let sampleRate: Double
        let channelCount: AVAudioChannelCount
        let pressBuffers: [KeyGroup: [AVAudioPCMBuffer]]
        let releaseBuffers: [KeyGroup: [AVAudioPCMBuffer]]

        init(
            id: String,
            format: AVAudioFormat,
            pressBuffers: [KeyGroup: [AVAudioPCMBuffer]],
            releaseBuffers: [KeyGroup: [AVAudioPCMBuffer]]
        ) {
            self.id = id
            self.sampleRate = format.sampleRate
            self.channelCount = format.channelCount
            self.pressBuffers = pressBuffers
            self.releaseBuffers = releaseBuffers
        }

        func buffers(for group: KeyGroup, phase: KeyPhase) -> [AVAudioPCMBuffer] {
            switch phase {
            case .press:
                if let list = pressBuffers[group], !list.isEmpty {
                    return list
                }
                return pressBuffers[.alpha] ?? []
            case .release:
                // Never fall back to press buffers for a release event.
                return releaseBuffers[group] ?? []
            }
        }
    }

    private final class Voice {
        let player: AVAudioPlayerNode
        let varispeed: AVAudioUnitVarispeed
        let mixer: AVAudioMixerNode
        var isPlaying: Bool = false
        var generation: UInt64 = 0
        var startTime: UInt64 = 0

        init(player: AVAudioPlayerNode, varispeed: AVAudioUnitVarispeed, mixer: AVAudioMixerNode) {
            self.player = player
            self.varispeed = varispeed
            self.mixer = mixer
        }
    }

    /// Lock ordering: `lifecycleLock` -> `voiceLock`.
    /// `stateLock` is never nested with `lifecycleLock` or `voiceLock`.
    private final class AudioGraph: @unchecked Sendable {
        let engine: AVAudioEngine
        let canonicalFormat: AVAudioFormat
        let outputChannelCount: AVAudioChannelCount
        let masterMixer: AVAudioMixerNode
        let toneEQ: AVAudioUnitEQ
        let reverb: AVAudioUnitReverb
        let peakLimiter: AVAudioUnitEffect
        let previewPlayer: AVAudioPlayerNode
        let previewReleasePlayer: AVAudioPlayerNode
        let voices: [Voice]

        private let lifecycleLock = NSLock()
        private let voiceLock = NSLock()
        private var ready: Bool = false
        private var isTornDown: Bool = false
        private var configObserver: NSObjectProtocol?

        init(
            engine: AVAudioEngine,
            canonicalFormat: AVAudioFormat,
            outputChannelCount: AVAudioChannelCount,
            masterMixer: AVAudioMixerNode,
            toneEQ: AVAudioUnitEQ,
            reverb: AVAudioUnitReverb,
            peakLimiter: AVAudioUnitEffect,
            previewPlayer: AVAudioPlayerNode,
            previewReleasePlayer: AVAudioPlayerNode,
            voices: [Voice]
        ) {
            self.engine = engine
            self.canonicalFormat = canonicalFormat
            self.outputChannelCount = outputChannelCount
            self.masterMixer = masterMixer
            self.toneEQ = toneEQ
            self.reverb = reverb
            self.peakLimiter = peakLimiter
            self.previewPlayer = previewPlayer
            self.previewReleasePlayer = previewReleasePlayer
            self.voices = voices
        }

        var isReadyAndRunning: Bool {
            lifecycleLock.lock()
            defer { lifecycleLock.unlock() }
            return !isTornDown && ready && engine.isRunning
        }

        func hardwareOutputFormat() -> (sampleRate: Double, channelCount: AVAudioChannelCount)? {
            lifecycleLock.lock()
            defer { lifecycleLock.unlock() }
            guard !isTornDown else { return nil }
            let format = engine.outputNode.outputFormat(forBus: 0)
            guard format.sampleRate >= 8000, format.sampleRate <= 192000, format.channelCount > 0 else {
                return nil
            }
            return (format.sampleRate, format.channelCount)
        }

        func setConfigObserver(_ observer: NSObjectProtocol?) {
            lifecycleLock.lock()
            if isTornDown {
                lifecycleLock.unlock()
                if let observer {
                    NotificationCenter.default.removeObserver(observer)
                }
                return
            }
            configObserver = observer
            lifecycleLock.unlock()
        }

        @discardableResult
        func start() -> Bool {
            lifecycleLock.lock()
            defer { lifecycleLock.unlock() }
            guard !isTornDown else { return false }
            if engine.isRunning {
                ready = true
                return true
            }
            resetVoiceStates()
            engine.prepare()
            do {
                try engine.start()
                ready = true
                return true
            } catch {
                ready = false
                return false
            }
        }

        func markUnavailable() {
            lifecycleLock.lock()
            ready = false
            lifecycleLock.unlock()
        }

        func applyMix(_ mix: MixState) {
            lifecycleLock.lock()
            defer { lifecycleLock.unlock() }
            guard !isTornDown else { return }
            let tone = Float(mix.toneBalance)
            toneEQ.bands[0].gain = -tone * 6.0 // Low-shelf @ 220 Hz ("Thock")
            toneEQ.bands[1].gain = tone * 6.0  // High-shelf @ 3800 Hz ("Clack")
            reverb.wetDryMix = Float(mix.reverbMix * 100.0)
        }

        /// Returns `false` if the graph is torn down or not currently running.
        func playVoice(
            buffer: AVAudioPCMBuffer,
            rate: Float,
            pan: Float,
            gain: Float
        ) -> Bool {
            lifecycleLock.lock()
            defer { lifecycleLock.unlock() }
            guard !isTornDown, ready, engine.isRunning else { return false }
            guard buffer.format.sampleRate == canonicalFormat.sampleRate,
                  buffer.format.channelCount == canonicalFormat.channelCount else {
                return false
            }

            let allocation = allocateVoice()
            let voice = allocation.voice
            let voiceIndex = allocation.index
            let generation = allocation.generation

            // Stop a stolen active voice before changing varispeed rate to avoid pitch glitches.
            if allocation.wasPlaying {
                voice.player.stop()
            }

            voice.varispeed.rate = rate
            voice.mixer.pan = pan
            voice.mixer.outputVolume = gain

            voice.player.scheduleBuffer(
                buffer,
                at: nil,
                options: .interrupts,
                completionCallbackType: .dataPlayedBack
            ) { [weak self] _ in
                self?.markVoiceFinished(index: voiceIndex, generation: generation)
            }

            if !voice.player.isPlaying {
                voice.player.play()
            }
            return true
        }

        /// Returns `false` if the graph is torn down or not currently running.
        func playPreview(buffer: AVAudioPCMBuffer, volume: Float) -> Bool {
            lifecycleLock.lock()
            defer { lifecycleLock.unlock() }
            guard !isTornDown, ready, engine.isRunning else { return false }
            guard buffer.format.sampleRate == canonicalFormat.sampleRate,
                  buffer.format.channelCount == canonicalFormat.channelCount else {
                return false
            }

            previewReleasePlayer.stop()
            previewPlayer.volume = max(0.0, min(1.0, volume))
            previewPlayer.scheduleBuffer(buffer, at: nil, options: .interrupts, completionHandler: nil)
            if !previewPlayer.isPlaying {
                previewPlayer.play()
            }
            return true
        }

        /// Plays the delayed upstroke release sample for a pack preview without cutting off the press tail.
        func playPreviewRelease(buffer: AVAudioPCMBuffer, volume: Float) -> Bool {
            lifecycleLock.lock()
            defer { lifecycleLock.unlock() }
            guard !isTornDown, ready, engine.isRunning else { return false }
            guard buffer.format.sampleRate == canonicalFormat.sampleRate,
                  buffer.format.channelCount == canonicalFormat.channelCount else {
                return false
            }

            previewReleasePlayer.volume = max(0.0, min(1.0, volume))
            previewReleasePlayer.scheduleBuffer(buffer, at: nil, options: .interrupts, completionHandler: nil)
            if !previewReleasePlayer.isPlaying {
                previewReleasePlayer.play()
            }
            return true
        }

        func teardown() {
            lifecycleLock.lock()
            guard !isTornDown else {
                lifecycleLock.unlock()
                return
            }
            isTornDown = true
            ready = false
            let observer = configObserver
            configObserver = nil
            previewPlayer.stop()
            previewReleasePlayer.stop()
            resetVoiceStates()
            engine.stop()
            lifecycleLock.unlock()

            if let observer {
                NotificationCenter.default.removeObserver(observer)
            }
        }

        private func allocateVoice() -> (index: Int, voice: Voice, generation: UInt64, wasPlaying: Bool) {
            voiceLock.lock()
            defer { voiceLock.unlock() }

            var chosenIndex = 0
            if let idleIndex = voices.firstIndex(where: { !$0.isPlaying }) {
                chosenIndex = idleIndex
            } else {
                var oldestTime = UInt64.max
                for index in voices.indices {
                    if voices[index].startTime < oldestTime {
                        oldestTime = voices[index].startTime
                        chosenIndex = index
                    }
                }
            }

            let voice = voices[chosenIndex]
            let wasPlaying = voice.isPlaying
            let nextGen = voice.generation &+ 1
            voice.generation = nextGen
            voice.isPlaying = true
            voice.startTime = DispatchTime.now().uptimeNanoseconds
            return (chosenIndex, voice, nextGen, wasPlaying)
        }

        private func markVoiceFinished(index: Int, generation: UInt64) {
            voiceLock.lock()
            if voices.indices.contains(index), voices[index].generation == generation {
                voices[index].isPlaying = false
            }
            voiceLock.unlock()
        }

        private func resetVoiceStates() {
            voiceLock.lock()
            for voice in voices {
                voice.isPlaying = false
                voice.generation &+= 1
                voice.startTime = 0
            }
            voiceLock.unlock()
        }
    }

    private struct PreviewCacheKey: Hashable, Sendable {
        let packId: String
        let sampleRate: Double
        /// Path + size + mtime of the preview press/release files, so a pack
        /// removed and re-imported under the same ID cannot serve stale audio.
        let contentFingerprint: String
    }

    private struct PreviewCacheEntry {
        let press: AVAudioPCMBuffer
        let release: AVAudioPCMBuffer?
    }

    private final class ConversionInputState: @unchecked Sendable {
        var didProvideInput = false
    }

    private let playbackQueue = DispatchQueue(label: "com.klickr.audio.playback", qos: .userInteractive)
    private let engineQueue = DispatchQueue(label: "com.klickr.audio.engine", qos: .userInteractive)
    private let loadQueue = DispatchQueue(label: "com.klickr.audio.loader", qos: .userInitiated)

    private let stateLock = NSLock()
    private var graph: AudioGraph?
    private var loadedPack: LoadedPack?
    private var loadedPackIdValue: String?
    private var lastWorkingPack: SoundPack?
    private var lastLoadErrorValue: String?
    private var loadGeneration: UInt64 = 0
    private var previewGeneration: UInt64 = 0
    private var playbackGeneration: UInt64 = 0
    private var roundRobinState: [BufferKey: RoundRobinState] = [:]
    private var mixState = MixState()
    private var previewCache: [PreviewCacheKey: PreviewCacheEntry] = [:]
    private var previewCacheOrder: [PreviewCacheKey] = []
    private var pendingPreviewReleaseWorkItem: DispatchWorkItem?
    private var pendingConfigWorkItem: DispatchWorkItem?
    private var pendingRetryWorkItem: DispatchWorkItem?
    private var lastRestartAttemptTime: TimeInterval = 0
    private var consecutiveStartFailures: Int = 0
    private var defaultOutputListener: AudioObjectPropertyListenerBlock?

    public var isReady: Bool {
        stateLock.lock()
        let activeGraph = graph
        stateLock.unlock()
        return activeGraph?.isReadyAndRunning == true
    }

    public var loadedPackId: String? {
        stateLock.lock()
        defer { stateLock.unlock() }
        return loadedPackIdValue
    }

    public var lastLoadError: String? {
        stateLock.lock()
        defer { stateLock.unlock() }
        return lastLoadErrorValue
    }

    private init() {
        let initialMix = currentMixFromSettings()
        stateLock.lock()
        mixState = initialMix
        stateLock.unlock()

        installDefaultOutputDeviceListener()

        engineQueue.sync {
            _ = self.buildAndInstallGraph(previous: nil)
        }
    }

    deinit {
        removeDefaultOutputDeviceListener()

        stateLock.lock()
        let existingGraph = graph
        graph = nil
        pendingPreviewReleaseWorkItem?.cancel()
        pendingPreviewReleaseWorkItem = nil
        pendingConfigWorkItem?.cancel()
        pendingConfigWorkItem = nil
        pendingRetryWorkItem?.cancel()
        pendingRetryWorkItem = nil
        stateLock.unlock()

        existingGraph?.teardown()
    }

    // MARK: - Public API

    public func loadPack(_ pack: SoundPack) {
        stateLock.lock()
        loadGeneration &+= 1
        let generation = loadGeneration
        let targetFormat = graph?.canonicalFormat
        stateLock.unlock()

        loadQueue.async { [weak self] in
            guard let self else { return }
            guard let format = targetFormat ?? self.currentCanonicalFormat() else {
                // Keep lastWorkingPack intact; wait for audio graph recovery if hardware is missing.
                let errorText = "Audio output device is not ready."
                var shouldPublish = false
                self.stateLock.lock()
                if self.loadGeneration == generation {
                    self.lastLoadErrorValue = errorText
                    shouldPublish = true
                    if self.loadedPack == nil {
                        self.lastWorkingPack = pack
                    }
                }
                self.stateLock.unlock()
                if shouldPublish {
                    self.publishLoadError(errorText)
                }
                self.scheduleEngineRestartIfNeeded(throttled: true)
                return
            }
            self.decodeAndInstallPack(pack, format: format, generation: generation)
        }
    }

    public func applyMixSettings(_ settings: SettingsSnapshot) {
        let clampedTone = max(-1.0, min(1.0, settings.toneBalance))
        let clampedReverb = max(0.0, min(Self.maxReverbMix, settings.reverbMix))
        let nextMix = MixState(toneBalance: clampedTone, reverbMix: clampedReverb)

        stateLock.lock()
        mixState = nextMix
        let activeGraph = graph
        stateLock.unlock()

        activeGraph?.applyMix(nextMix)
    }

    public func play(
        group: KeyGroup,
        phase: KeyPhase,
        tier: VelocityTier,
        keyCode: UInt16,
        volumeMultiplier: Double,
        settings: SettingsSnapshot
    ) {
        playInternal(
            group: group,
            phase: phase,
            tier: tier,
            keyCode: keyCode,
            volumeMultiplier: volumeMultiplier,
            settings: settings,
            bypassEnabled: false
        )
    }

    /// Drops every click currently queued on the playback queue (called on
    /// mute / pause transitions and monitor stop).
    public func invalidateQueuedPlayback() {
        stateLock.lock()
        playbackGeneration &+= 1
        stateLock.unlock()
    }

    /// Pure stale/mute guard for queued playback, evaluated at play time.
    public static func shouldPlayQueuedSound(
        enqueuedAt: TimeInterval,
        now: TimeInterval,
        isEnabled: Bool,
        bypassEnabled: Bool,
        maxAgeSeconds: TimeInterval = 0.080
    ) -> Bool {
        if !bypassEnabled && !isEnabled {
            return false
        }
        guard enqueuedAt.isFinite, now.isFinite else { return false }
        let age = now - enqueuedAt
        return age >= -0.01 && age <= max(0, maxAgeSeconds)
    }

    public func testSound(group: KeyGroup = .alpha, phase: KeyPhase = .press) {
        let settings = AppSettings.shared.snapshot()
        guard settings.volume > 0.001 else { return }

        playInternal(
            group: group,
            phase: phase,
            tier: .hard,
            keyCode: group == .space ? 49 : (group == .enter ? 36 : 0),
            volumeMultiplier: 1.0,
            settings: settings,
            bypassEnabled: true
        )
    }

    /// Evicts cached preview audio for a pack (call on remove / re-import /
    /// restore) and cancels any in-flight preview decode for it.
    public func invalidatePreviewCache(packId: String) {
        stateLock.lock()
        previewGeneration &+= 1
        pendingPreviewReleaseWorkItem?.cancel()
        pendingPreviewReleaseWorkItem = nil
        let normalizedId = packId.lowercased()
        previewCache = previewCache.filter { $0.key.packId.lowercased() != normalizedId }
        previewCacheOrder.removeAll { $0.packId.lowercased() == normalizedId }
        stateLock.unlock()
    }

    private static func previewContentFingerprint(for pack: SoundPack) -> String {
        func describe(_ url: URL?) -> String {
            guard let url else { return "none" }
            let values = try? url.resourceValues(forKeys: [.fileSizeKey, .contentModificationDateKey])
            let size = values?.fileSize ?? -1
            let modified = values?.contentModificationDate?.timeIntervalSince1970 ?? -1
            return "\(url.path)|\(size)|\(modified)"
        }
        return describe(previewURL(for: pack)) + "#" + describe(previewReleaseURL(for: pack))
    }

    public func preview(pack: SoundPack) {
        let settings = AppSettings.shared.snapshot()
        guard settings.volume > 0.001 else { return }

        stateLock.lock()
        previewGeneration &+= 1
        let generation = previewGeneration
        pendingPreviewReleaseWorkItem?.cancel()
        pendingPreviewReleaseWorkItem = nil
        let activeGraph = graph
        stateLock.unlock()

        guard let activeGraph else {
            scheduleEngineRestartIfNeeded(throttled: true)
            return
        }

        let format = activeGraph.canonicalFormat
        let cacheKey = PreviewCacheKey(
            packId: pack.id,
            sampleRate: format.sampleRate,
            contentFingerprint: Self.previewContentFingerprint(for: pack)
        )

        stateLock.lock()
        let cached = previewCache[cacheKey]
        if cached != nil {
            touchPreviewCacheKeyLocked(cacheKey)
        }
        stateLock.unlock()

        if let cached {
            let pressGain = Self.normalizedPreviewPressGain(volume: settings.volume)
            if !activeGraph.playPreview(buffer: cached.press, volume: pressGain) {
                scheduleEngineRestartIfNeeded(throttled: true)
                return
            }
            if cached.release != nil {
                schedulePreviewRelease(cacheKey: cacheKey, generation: generation, settings: settings)
            }
            return
        }

        loadQueue.async { [weak self] in
            guard let self else { return }
            guard let url = Self.previewURL(for: pack),
                  let pressBuffer = Self.loadAndConvertPCMBuffer(from: url, targetFormat: format) else {
                return
            }
            let releaseBuffer = Self.previewReleaseURL(for: pack).flatMap {
                Self.loadAndConvertPCMBuffer(from: $0, targetFormat: format)
            }
            let entry = PreviewCacheEntry(press: pressBuffer, release: releaseBuffer)

            self.stateLock.lock()
            let isLatestPreview = (self.previewGeneration == generation)
            if isLatestPreview {
                self.previewCache[cacheKey] = entry
                self.touchPreviewCacheKeyLocked(cacheKey)
                while self.previewCacheOrder.count > Self.maxPreviewCacheEntries {
                    let evicted = self.previewCacheOrder.removeFirst()
                    self.previewCache.removeValue(forKey: evicted)
                }
            }
            let currentGraph = self.graph
            self.stateLock.unlock()

            guard isLatestPreview, let currentGraph else { return }
            guard currentGraph.canonicalFormat.sampleRate == pressBuffer.format.sampleRate else {
                // Sample rate changed during decode (e.g., Bluetooth HFP switch); skip stale-rate buffer without spuriously restarting.
                return
            }
            let latestSettings = AppSettings.shared.snapshot()
            guard latestSettings.volume > 0.001 else { return }

            let pressGain = Self.normalizedPreviewPressGain(volume: latestSettings.volume)
            if !currentGraph.playPreview(buffer: pressBuffer, volume: pressGain) {
                self.scheduleEngineRestartIfNeeded(throttled: true)
                return
            }
            if releaseBuffer != nil {
                self.schedulePreviewRelease(cacheKey: cacheKey, generation: generation, settings: latestSettings)
            }
        }
    }

    private static func normalizedPreviewPressGain(volume: Double) -> Float {
        Float(max(0.0, min(1.0, volume))) * previewPressGainScale
    }

    private static func normalizedPreviewReleaseGain(volume: Double, releaseVolume: Double) -> Float {
        let base = Float(max(0.0, min(1.0, volume)))
        let rel = Float(max(0.0, min(1.0, releaseVolume)))
        return base * previewPressGainScale * rel * previewReleaseGainScale
    }

    private func schedulePreviewRelease(
        cacheKey: PreviewCacheKey,
        generation: UInt64,
        settings: SettingsSnapshot
    ) {
        guard settings.releaseEnabled, settings.releaseVolume > 0.001 else { return }
        let workItem = DispatchWorkItem { [weak self] in
            guard let self else { return }
            let latestSettings = AppSettings.shared.snapshot()
            guard latestSettings.releaseEnabled,
                  latestSettings.volume > 0.001,
                  latestSettings.releaseVolume > 0.001 else {
                return
            }

            self.stateLock.lock()
            guard self.previewGeneration == generation,
                  let currentGraph = self.graph,
                  let releaseBuffer = self.previewCache[cacheKey]?.release,
                  releaseBuffer.format.sampleRate == currentGraph.canonicalFormat.sampleRate else {
                self.stateLock.unlock()
                return
            }
            self.pendingPreviewReleaseWorkItem = nil
            self.stateLock.unlock()

            let gain = Self.normalizedPreviewReleaseGain(
                volume: latestSettings.volume,
                releaseVolume: latestSettings.releaseVolume
            )
            _ = currentGraph.playPreviewRelease(buffer: releaseBuffer, volume: gain)
        }

        stateLock.lock()
        guard previewGeneration == generation else {
            stateLock.unlock()
            return
        }
        pendingPreviewReleaseWorkItem?.cancel()
        pendingPreviewReleaseWorkItem = workItem
        stateLock.unlock()

        playbackQueue.asyncAfter(deadline: .now() + Self.previewReleaseDelaySeconds, execute: workItem)
    }

    // MARK: - Playback Core

    private func playInternal(
        group: KeyGroup,
        phase: KeyPhase,
        tier: VelocityTier,
        keyCode: UInt16,
        volumeMultiplier: Double,
        settings: SettingsSnapshot,
        bypassEnabled: Bool
    ) {
        if !bypassEnabled {
            guard settings.isEnabled else { return }
            if phase == .release && !settings.releaseEnabled { return }
        }
        guard settings.volume > 0.001 else { return }

        let releaseScale: Float = phase == .release
            ? Float(max(0.0, min(1.0, settings.releaseVolume)))
            : 1.0
        guard releaseScale > 0.001 else { return }

        let enqueuedAt = ProcessInfo.processInfo.systemUptime
        stateLock.lock()
        let generation = playbackGeneration
        stateLock.unlock()

        // Dispatch audio lock acquisition & AVAudioPlayerNode scheduling off CGEventTap callback thread.
        playbackQueue.async { [weak self] in
            self?.performPlayOnPlaybackQueue(
                group: group,
                phase: phase,
                tier: tier,
                keyCode: keyCode,
                volumeMultiplier: volumeMultiplier,
                settings: settings,
                releaseScale: releaseScale,
                bypassEnabled: bypassEnabled,
                enqueuedAt: enqueuedAt,
                generation: generation
            )
        }
    }

    private func performPlayOnPlaybackQueue(
        group: KeyGroup,
        phase: KeyPhase,
        tier: VelocityTier,
        keyCode: UInt16,
        volumeMultiplier: Double,
        settings: SettingsSnapshot,
        releaseScale: Float,
        bypassEnabled: Bool,
        enqueuedAt: TimeInterval,
        generation: UInt64
    ) {
        // Re-check at play time: drop clicks queued before a mute/pause
        // (generation bump), clicks that went stale in a backlog, and clicks
        // whose release sounds were disabled while queued.
        stateLock.lock()
        let generationIsCurrent = playbackGeneration == generation
        stateLock.unlock()
        guard generationIsCurrent else { return }

        let freshSettings = AppSettings.shared.snapshot()
        guard Self.shouldPlayQueuedSound(
            enqueuedAt: enqueuedAt,
            now: ProcessInfo.processInfo.systemUptime,
            isEnabled: freshSettings.isEnabled,
            bypassEnabled: bypassEnabled
        ) else { return }
        if !bypassEnabled && phase == .release && !freshSettings.releaseEnabled {
            return
        }

        stateLock.lock()
        guard let activeGraph = graph else {
            stateLock.unlock()
            scheduleEngineRestartIfNeeded(throttled: true)
            return
        }
        guard let pack = loadedPack,
              pack.sampleRate == activeGraph.canonicalFormat.sampleRate,
              pack.channelCount == activeGraph.canonicalFormat.channelCount else {
            stateLock.unlock()
            if !activeGraph.isReadyAndRunning {
                scheduleEngineRestartIfNeeded(throttled: true)
            }
            return
        }

        let buffers = pack.buffers(for: group, phase: phase)
        guard !buffers.isEmpty else {
            stateLock.unlock()
            return
        }

        let selectedBuffer = selectRoundRobinBuffer(
            from: buffers,
            for: BufferKey(group: group, phase: phase)
        )
        stateLock.unlock()

        // Dynamic velocity curve normalized to [0.0, 1.0] without crushing hard/slam together.
        let tierAccent: Float
        switch tier {
        case .soft: tierAccent = 0.78
        case .medium: tierAccent = 0.88
        case .hard: tierAccent = 0.94
        case .slam: tierAccent = 1.00
        }

        let baseVolume = Float(max(0.0, min(1.0, settings.volume)))
        let velocityScale = Float(max(0.0, min(1.05, volumeMultiplier))) / 1.05
        let gain = max(0.0, min(1.0, baseVolume * tierAccent * velocityScale * releaseScale))
        guard gain > 0.0005 else { return }

        let pan: Float
        if settings.spatialAudio {
            let width = Float(max(0.0, min(1.0, settings.spatialWidth)))
            pan = max(-1.0, min(1.0, KeyGroup.panPosition(for: keyCode) * width))
        } else {
            pan = 0.0
        }

        let rate: Float
        if settings.pitchVariation {
            if tier == .slam && phase == .press {
                rate = Float.random(in: 0.980...1.020)
            } else {
                rate = Float.random(in: 0.985...1.015)
            }
        } else {
            rate = 1.0
        }

        if !activeGraph.playVoice(buffer: selectedBuffer, rate: rate, pan: pan, gain: gain) {
            scheduleEngineRestartIfNeeded(throttled: true)
        }
    }

    private func selectRoundRobinBuffer(from buffers: [AVAudioPCMBuffer], for key: BufferKey) -> AVAudioPCMBuffer {
        if buffers.count == 1 {
            return buffers[0]
        }

        var state = roundRobinState[key] ?? RoundRobinState()
        var index = state.nextIndex % buffers.count
        if buffers.count >= 3 && Int.random(in: 0..<3) == 0 {
            index = (index + 1) % buffers.count
        }
        if index == state.lastIndex {
            index = (index + 1) % buffers.count
        }
        state.lastIndex = index
        state.nextIndex = (index + 1) % buffers.count
        roundRobinState[key] = state
        return buffers[index]
    }

    private func touchPreviewCacheKeyLocked(_ key: PreviewCacheKey) {
        previewCacheOrder.removeAll { $0 == key }
        previewCacheOrder.append(key)
    }

    // MARK: - Pack Loading & Conversion

    private func decodeAndInstallPack(_ pack: SoundPack, format: AVAudioFormat, generation: UInt64) {
        var pressBuffers: [KeyGroup: [AVAudioPCMBuffer]] = [:]
        var releaseBuffers: [KeyGroup: [AVAudioPCMBuffer]] = [:]
        var decodedByPath: [URL: AVAudioPCMBuffer] = [:]
        var failedFileNames: [String] = []
        var failedPaths: Set<String> = []

        func buffer(for url: URL) -> AVAudioPCMBuffer? {
            if let existing = decodedByPath[url] {
                return existing
            }
            guard let converted = Self.loadAndConvertPCMBuffer(from: url, targetFormat: format) else {
                if failedPaths.insert(url.path).inserted {
                    failedFileNames.append(url.lastPathComponent)
                }
                return nil
            }
            decodedByPath[url] = converted
            return converted
        }

        // Check cancellation between groups so rapid pack switching stays instant.
        for group in KeyGroup.allCases {
            guard isCurrentLoadGeneration(generation) else { return }

            let pressURLs = pack.soundURLs(for: group, phase: .press)
            let pressList = pressURLs.compactMap { buffer(for: $0) }
            if !pressList.isEmpty {
                pressBuffers[group] = pressList
            }

            let releaseURLs = pack.soundURLs(for: group, phase: .release)
            let releaseList = releaseURLs.compactMap { buffer(for: $0) }
            if !releaseList.isEmpty {
                releaseBuffers[group] = releaseList
            }
        }

        guard !pressBuffers.isEmpty else {
            let errorText = Self.partialPackWarning(packName: pack.name, failedFileNames: failedFileNames)
                .map { $0 + " No playable press audio files were loaded." }
                ?? "Sound pack '\(pack.name)' contains no playable press audio files."
            var shouldPublish = false
            stateLock.lock()
            if loadGeneration == generation {
                lastLoadErrorValue = errorText
                shouldPublish = true
            }
            stateLock.unlock()
            if shouldPublish {
                publishLoadError(errorText)
            }
            return
        }

        let newLoadedPack = LoadedPack(
            id: pack.id,
            format: format,
            pressBuffers: pressBuffers,
            releaseBuffers: releaseBuffers
        )

        stateLock.lock()
        guard loadGeneration == generation else {
            stateLock.unlock()
            return
        }
        // If sample rate changed mid-load, re-run with the active graph format.
        if let activeFormat = graph?.canonicalFormat, activeFormat.sampleRate != format.sampleRate {
            stateLock.unlock()
            decodeAndInstallPack(pack, format: activeFormat, generation: generation)
            return
        }
        // A partially-decoded pack still installs, but the failed files are
        // surfaced instead of silently clearing the error.
        let warning = Self.partialPackWarning(packName: pack.name, failedFileNames: failedFileNames)
        loadedPack = newLoadedPack
        loadedPackIdValue = pack.id
        lastWorkingPack = pack
        lastLoadErrorValue = warning
        roundRobinState.removeAll(keepingCapacity: true)
        stateLock.unlock()
        publishLoadError(warning)
    }

    /// User-visible warning naming files that failed to decode, or nil when
    /// every referenced file loaded.
    public static func partialPackWarning(packName: String, failedFileNames: [String]) -> String? {
        guard !failedFileNames.isEmpty else { return nil }
        let shown = failedFileNames.prefix(3).joined(separator: ", ")
        let remainder = failedFileNames.count - min(3, failedFileNames.count)
        let suffix = remainder > 0 ? " (+\(remainder) more)" : ""
        return "Sound pack '\(packName)' loaded with \(failedFileNames.count) unreadable file(s): \(shown)\(suffix)."
    }

    private func publishLoadError(_ message: String?) {
        DispatchQueue.main.async { [weak self] in
            guard let self else { return }
            if self.latestLoadError != message {
                self.latestLoadError = message
            }
        }
    }

    private func isCurrentLoadGeneration(_ generation: UInt64) -> Bool {
        stateLock.lock()
        defer { stateLock.unlock() }
        return loadGeneration == generation
    }

    private static func previewURL(for pack: SoundPack) -> URL? {
        for group in [KeyGroup.alpha, .space, .enter, .modifier, .backspace, .navigation] {
            if let first = pack.soundURLs(for: group, phase: .press).first {
                return first
            }
        }
        return nil
    }

    private static func previewReleaseURL(for pack: SoundPack) -> URL? {
        for group in [KeyGroup.alpha, .space, .enter, .modifier, .backspace, .navigation] {
            if let first = pack.soundURLs(for: group, phase: .release).first {
                return first
            }
        }
        return nil
    }

    private static func loadAndConvertPCMBuffer(from url: URL, targetFormat: AVAudioFormat) -> AVAudioPCMBuffer? {
        do {
            let file = try AVAudioFile(forReading: url)
            let sourceFormat = file.processingFormat
            guard file.length > 0,
                  file.length <= maxSupportedFrames,
                  sourceFormat.sampleRate >= minSupportedSampleRate,
                  sourceFormat.sampleRate <= maxSupportedSampleRate,
                  sourceFormat.channelCount >= 1,
                  sourceFormat.channelCount <= maxSupportedChannels else {
                return nil
            }

            let maxFrames = AVAudioFramePosition(sourceFormat.sampleRate * maxBufferDurationSeconds)
            let framesToRead = AVAudioFrameCount(max(0, min(file.length, maxFrames)))
            guard framesToRead > 0 else { return nil }

            guard let sourceBuffer = AVAudioPCMBuffer(pcmFormat: sourceFormat, frameCapacity: framesToRead) else {
                return nil
            }
            try file.read(into: sourceBuffer, frameCount: framesToRead)
            guard sourceBuffer.frameLength > 0 else { return nil }

            if sourceFormat.sampleRate == targetFormat.sampleRate &&
                sourceFormat.channelCount == targetFormat.channelCount &&
                sourceFormat.commonFormat == targetFormat.commonFormat &&
                sourceFormat.isInterleaved == targetFormat.isInterleaved {
                return sourceBuffer
            }

            guard let converter = AVAudioConverter(from: sourceFormat, to: targetFormat) else {
                return nil
            }
            converter.sampleRateConverterQuality = AVAudioQuality.high.rawValue
            if sourceFormat.channelCount == 1 && targetFormat.channelCount == 2 {
                converter.channelMap = [0, 0]
            }

            let ratio = targetFormat.sampleRate / sourceFormat.sampleRate
            let estimatedCapacity = AVAudioFrameCount(ceil(Double(sourceBuffer.frameLength) * ratio)) + 128
            guard let outputBuffer = AVAudioPCMBuffer(pcmFormat: targetFormat, frameCapacity: estimatedCapacity) else {
                return nil
            }

            let inputState = ConversionInputState()
            var conversionError: NSError?
            let status = converter.convert(to: outputBuffer, error: &conversionError) { _, outStatus in
                if inputState.didProvideInput {
                    outStatus.pointee = .endOfStream
                    return nil
                }
                inputState.didProvideInput = true
                outStatus.pointee = .haveData
                return sourceBuffer
            }

            guard conversionError == nil,
                  (status == .haveData || status == .endOfStream || status == .inputRanDry),
                  outputBuffer.frameLength > 0 else {
                return nil
            }
            return outputBuffer
        } catch {
            return nil
        }
    }

    // MARK: - Audio Graph & Device Change Recovery

    private func buildAndInstallGraph(previous: AudioGraph?) -> AudioGraph? {
        let engine = AVAudioEngine()
        let hwFormat = engine.outputNode.outputFormat(forBus: 0)
        guard hwFormat.sampleRate >= 8000, hwFormat.sampleRate <= 192000, hwFormat.channelCount > 0 else {
            stateLock.lock()
            graph = nil
            stateLock.unlock()
            previous?.teardown()
            scheduleBoundedRetryLockedOut()
            return nil
        }

        guard let canonicalFormat = AVAudioFormat(standardFormatWithSampleRate: hwFormat.sampleRate, channels: 2) else {
            scheduleBoundedRetryLockedOut()
            return nil
        }

        let masterMixer = AVAudioMixerNode()
        masterMixer.outputVolume = Self.masterHeadroomVolume

        let toneEQ = AVAudioUnitEQ(numberOfBands: 2)
        let lowShelf = toneEQ.bands[0]
        lowShelf.filterType = .lowShelf
        lowShelf.frequency = 220
        lowShelf.bandwidth = 0.7
        lowShelf.gain = 0
        lowShelf.bypass = false

        let highShelf = toneEQ.bands[1]
        highShelf.filterType = .highShelf
        highShelf.frequency = 3800
        highShelf.bandwidth = 0.7
        highShelf.gain = 0
        highShelf.bypass = false

        let reverb = AVAudioUnitReverb()
        reverb.loadFactoryPreset(.smallRoom)
        reverb.wetDryMix = 0

        let limiterDescription = AudioComponentDescription(
            componentType: kAudioUnitType_Effect,
            componentSubType: kAudioUnitSubType_PeakLimiter,
            componentManufacturer: kAudioUnitManufacturer_Apple,
            componentFlags: 0,
            componentFlagsMask: 0
        )
        let peakLimiter = AVAudioUnitEffect(audioComponentDescription: limiterDescription)

        engine.attach(masterMixer)
        engine.attach(toneEQ)
        engine.attach(reverb)
        engine.attach(peakLimiter)

        engine.connect(masterMixer, to: toneEQ, format: canonicalFormat)
        engine.connect(toneEQ, to: reverb, format: canonicalFormat)
        engine.connect(reverb, to: peakLimiter, format: canonicalFormat)
        let mainMixer = engine.mainMixerNode
        engine.connect(peakLimiter, to: mainMixer, format: canonicalFormat)
        engine.connect(mainMixer, to: engine.outputNode, format: nil)

        var voices: [Voice] = []
        voices.reserveCapacity(Self.voiceCount)
        for _ in 0..<Self.voiceCount {
            let player = AVAudioPlayerNode()
            let varispeed = AVAudioUnitVarispeed()
            varispeed.rate = 1.0
            let voiceMixer = AVAudioMixerNode()
            voiceMixer.pan = 0.0
            voiceMixer.outputVolume = 1.0

            engine.attach(player)
            engine.attach(varispeed)
            engine.attach(voiceMixer)

            engine.connect(player, to: varispeed, format: canonicalFormat)
            engine.connect(varispeed, to: voiceMixer, format: canonicalFormat)
            engine.connect(voiceMixer, to: masterMixer, format: canonicalFormat)

            voices.append(Voice(player: player, varispeed: varispeed, mixer: voiceMixer))
        }

        let previewPlayer = AVAudioPlayerNode()
        let previewReleasePlayer = AVAudioPlayerNode()
        engine.attach(previewPlayer)
        engine.attach(previewReleasePlayer)
        engine.connect(previewPlayer, to: masterMixer, format: canonicalFormat)
        engine.connect(previewReleasePlayer, to: masterMixer, format: canonicalFormat)

        let newGraph = AudioGraph(
            engine: engine,
            canonicalFormat: canonicalFormat,
            outputChannelCount: hwFormat.channelCount,
            masterMixer: masterMixer,
            toneEQ: toneEQ,
            reverb: reverb,
            peakLimiter: peakLimiter,
            previewPlayer: previewPlayer,
            previewReleasePlayer: previewReleasePlayer,
            voices: voices
        )

        stateLock.lock()
        let currentMix = mixState
        stateLock.unlock()
        newGraph.applyMix(currentMix)

        let started = newGraph.start()
        let observer = NotificationCenter.default.addObserver(
            forName: .AVAudioEngineConfigurationChange,
            object: engine,
            queue: nil
        ) { [weak self] _ in
            self?.scheduleConfigurationRecovery(resetBackoff: true)
        }
        newGraph.setConfigObserver(observer)

        stateLock.lock()
        graph = newGraph
        let packToReload = lastWorkingPack
        let previousRate = previous?.canonicalFormat.sampleRate
        let loadedRate = loadedPack?.sampleRate
        if started {
            consecutiveStartFailures = 0
            pendingRetryWorkItem?.cancel()
            pendingRetryWorkItem = nil
        }
        stateLock.unlock()

        // Teardown immediately on engineQueue; AudioGraph.lifecycleLock prevents races with in-flight play/preview.
        previous?.teardown()

        if !started {
            scheduleBoundedRetryLockedOut()
        }

        if let packToReload, (previousRate != canonicalFormat.sampleRate || loadedRate != canonicalFormat.sampleRate) {
            loadPack(packToReload)
        }

        return newGraph
    }

    private func installDefaultOutputDeviceListener() {
        var address = AudioObjectPropertyAddress(
            mSelector: kAudioHardwarePropertyDefaultOutputDevice,
            mScope: kAudioObjectPropertyScopeGlobal,
            mElement: kAudioObjectPropertyElementMain
        )
        let listener: AudioObjectPropertyListenerBlock = { [weak self] _, _ in
            self?.scheduleConfigurationRecovery(resetBackoff: true)
        }
        let status = AudioObjectAddPropertyListenerBlock(
            AudioObjectID(kAudioObjectSystemObject),
            &address,
            engineQueue,
            listener
        )
        if status == noErr {
            stateLock.lock()
            defaultOutputListener = listener
            stateLock.unlock()
        }
    }

    private func removeDefaultOutputDeviceListener() {
        stateLock.lock()
        let listener = defaultOutputListener
        defaultOutputListener = nil
        stateLock.unlock()

        guard let listener else { return }
        var address = AudioObjectPropertyAddress(
            mSelector: kAudioHardwarePropertyDefaultOutputDevice,
            mScope: kAudioObjectPropertyScopeGlobal,
            mElement: kAudioObjectPropertyElementMain
        )
        AudioObjectRemovePropertyListenerBlock(
            AudioObjectID(kAudioObjectSystemObject),
            &address,
            engineQueue,
            listener
        )
    }

    private func scheduleBoundedRetryLockedOut() {
        stateLock.lock()
        guard consecutiveStartFailures < Self.maxAutoRestartAttempts else {
            stateLock.unlock()
            return
        }
        consecutiveStartFailures += 1
        let attempt = consecutiveStartFailures
        pendingRetryWorkItem?.cancel()
        let delay = min(15.0, Double(1 << (attempt - 1)))
        let workItem = DispatchWorkItem { [weak self] in
            self?.handleConfigurationChange()
        }
        pendingRetryWorkItem = workItem
        stateLock.unlock()

        engineQueue.asyncAfter(deadline: .now() + delay, execute: workItem)
    }

    private func scheduleConfigurationRecovery(resetBackoff: Bool) {
        stateLock.lock()
        if resetBackoff {
            consecutiveStartFailures = 0
            pendingRetryWorkItem?.cancel()
            pendingRetryWorkItem = nil
        }
        pendingConfigWorkItem?.cancel()
        let workItem = DispatchWorkItem { [weak self] in
            self?.handleConfigurationChange()
        }
        pendingConfigWorkItem = workItem
        stateLock.unlock()

        engineQueue.asyncAfter(deadline: .now() + 0.08, execute: workItem)
    }

    private func scheduleEngineRestartIfNeeded(throttled: Bool) {
        if throttled {
            let now = ProcessInfo.processInfo.systemUptime
            stateLock.lock()
            guard now - lastRestartAttemptTime >= Self.restartCooldownSeconds else {
                stateLock.unlock()
                return
            }
            lastRestartAttemptTime = now
            stateLock.unlock()
        }

        engineQueue.async { [weak self] in
            self?.handleConfigurationChange()
        }
    }

    private func handleConfigurationChange() {
        stateLock.lock()
        let activeGraph = graph
        stateLock.unlock()

        guard let activeGraph else {
            _ = buildAndInstallGraph(previous: nil)
            return
        }

        guard let currentHardware = activeGraph.hardwareOutputFormat() else {
            activeGraph.markUnavailable()
            scheduleBoundedRetryLockedOut()
            return
        }

        if abs(currentHardware.sampleRate - activeGraph.canonicalFormat.sampleRate) > 1.0
            || currentHardware.channelCount != activeGraph.outputChannelCount {
            _ = buildAndInstallGraph(previous: activeGraph)
            return
        }

        if !activeGraph.isReadyAndRunning {
            if activeGraph.start() {
                stateLock.lock()
                consecutiveStartFailures = 0
                pendingRetryWorkItem?.cancel()
                pendingRetryWorkItem = nil
                stateLock.unlock()
            } else {
                _ = buildAndInstallGraph(previous: activeGraph)
            }
        }
    }

    private func currentCanonicalFormat() -> AVAudioFormat? {
        stateLock.lock()
        defer { stateLock.unlock() }
        return graph?.canonicalFormat
    }

    private func currentMixFromSettings() -> MixState {
        let snap = AppSettings.shared.snapshot()
        return MixState(
            toneBalance: max(-1.0, min(1.0, snap.toneBalance)),
            reverbMix: max(0.0, min(Self.maxReverbMix, snap.reverbMix))
        )
    }
}
