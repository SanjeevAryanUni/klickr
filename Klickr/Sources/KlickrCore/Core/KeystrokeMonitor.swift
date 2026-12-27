import Foundation
import AppKit
import Carbon
import CoreGraphics
import Combine

public struct KeystrokeTelemetry: Sendable {
    public let keyGroup: KeyGroup
    public let keyCode: UInt16
    public let phase: KeyPhase
    public let velocityTier: VelocityTier
    public let volumeMultiplier: Double
    public let impactG: Double?
    public let timestamp: TimeInterval
    public let sourceDescription: String

    public init(
        keyGroup: KeyGroup,
        keyCode: UInt16,
        phase: KeyPhase = .press,
        velocityTier: VelocityTier,
        volumeMultiplier: Double,
        impactG: Double? = nil,
        timestamp: TimeInterval,
        sourceDescription: String
    ) {
        self.keyGroup = keyGroup
        self.keyCode = keyCode
        self.phase = phase
        self.velocityTier = velocityTier
        self.volumeMultiplier = volumeMultiplier
        self.impactG = impactG
        self.timestamp = timestamp
        self.sourceDescription = sourceDescription
    }
}

public enum MonitorStatus: Equatable, Sendable {
    case active
    case disabled
    case pausedSecureInput
    case pausedMicActive
    case pausedExcludedApp(appName: String)
    case permissionRequired(accessibility: Bool, inputMonitoring: Bool)
    case error(String)
}

public struct KeyEventDecision: Equatable, Sendable {
    public let phase: KeyPhase
    public let shouldPlay: Bool
    public let isRepeat: Bool

    public init(phase: KeyPhase, shouldPlay: Bool, isRepeat: Bool) {
        self.phase = phase
        self.shouldPlay = shouldPlay
        self.isRepeat = isRepeat
    }
}

/// Pure, testable press/release/key-repeat state machine for normal and modifier keys.
public struct KeyStateTracker: Sendable {
    public private(set) var pressedKeys: Set<UInt16> = []
    public private(set) var previousModifierFlags: CGEventFlags = []

    // Standard macOS device-dependent modifier masks (IOLLEvent.h) for left/right disambiguation.
    private static let deviceLeftControlMask: UInt64  = 0x0000_0001
    private static let deviceLeftShiftMask: UInt64    = 0x0000_0002
    private static let deviceRightShiftMask: UInt64   = 0x0000_0004
    private static let deviceLeftCommandMask: UInt64  = 0x0000_0008
    private static let deviceRightCommandMask: UInt64 = 0x0000_0010
    private static let deviceLeftOptionMask: UInt64   = 0x0000_0020
    private static let deviceRightOptionMask: UInt64  = 0x0000_0040
    private static let deviceRightControlMask: UInt64 = 0x0000_2000

    public init(initialModifierFlags: CGEventFlags = []) {
        self.previousModifierFlags = initialModifierFlags
    }

    public mutating func reset(initialModifierFlags: CGEventFlags = []) {
        pressedKeys.removeAll()
        previousModifierFlags = initialModifierFlags
    }

    public mutating func handleKeyDown(
        keyCode: UInt16,
        isAutoRepeat: Bool,
        playKeyRepeat: Bool
    ) -> KeyEventDecision? {
        let alreadyPressed = pressedKeys.contains(keyCode)
        if isAutoRepeat || alreadyPressed {
            guard playKeyRepeat else { return nil }
            pressedKeys.insert(keyCode)
            return KeyEventDecision(phase: .press, shouldPlay: true, isRepeat: true)
        }

        pressedKeys.insert(keyCode)
        return KeyEventDecision(phase: .press, shouldPlay: true, isRepeat: false)
    }

    public mutating func handleKeyUp(
        keyCode: UInt16,
        releaseEnabled: Bool
    ) -> KeyEventDecision? {
        guard pressedKeys.remove(keyCode) != nil else { return nil }
        return KeyEventDecision(phase: .release, shouldPlay: releaseEnabled, isRepeat: false)
    }

    public mutating func handleFlagsChanged(
        keyCode: UInt16,
        flags: CGEventFlags,
        playModifierKeys: Bool,
        releaseEnabled: Bool
    ) -> KeyEventDecision? {
        defer { previousModifierFlags = flags }

        // Caps Lock toggles state on every tap, so each transition represents a discrete press.
        if keyCode == 57 {
            let changed = flags.contains(.maskAlphaShift) != previousModifierFlags.contains(.maskAlphaShift)
            guard changed else { return nil }
            return KeyEventDecision(phase: .press, shouldPlay: playModifierKeys, isRepeat: false)
        }

        guard let isDown = Self.modifierIsDown(keyCode: keyCode, flags: flags, previousFlags: previousModifierFlags) else {
            return nil
        }

        if isDown {
            let wasDown = pressedKeys.contains(keyCode)
            guard !wasDown else { return nil }
            pressedKeys.insert(keyCode)
            return KeyEventDecision(phase: .press, shouldPlay: playModifierKeys, isRepeat: false)
        } else {
            guard pressedKeys.remove(keyCode) != nil else { return nil }
            return KeyEventDecision(phase: .release, shouldPlay: playModifierKeys && releaseEnabled, isRepeat: false)
        }
    }

    private static func modifierIsDown(
        keyCode: UInt16,
        flags: CGEventFlags,
        previousFlags: CGEventFlags
    ) -> Bool? {
        let raw = flags.rawValue
        let prevRaw = previousFlags.rawValue

        let pair: (deviceMask: UInt64, pairMask: UInt64, genericFlag: CGEventFlags)?
        switch keyCode {
        case 56:
            pair = (deviceLeftShiftMask, deviceLeftShiftMask | deviceRightShiftMask, .maskShift)
        case 60:
            pair = (deviceRightShiftMask, deviceLeftShiftMask | deviceRightShiftMask, .maskShift)
        case 59:
            pair = (deviceLeftControlMask, deviceLeftControlMask | deviceRightControlMask, .maskControl)
        case 62:
            pair = (deviceRightControlMask, deviceLeftControlMask | deviceRightControlMask, .maskControl)
        case 58:
            pair = (deviceLeftOptionMask, deviceLeftOptionMask | deviceRightOptionMask, .maskAlternate)
        case 61:
            pair = (deviceRightOptionMask, deviceLeftOptionMask | deviceRightOptionMask, .maskAlternate)
        case 55:
            pair = (deviceLeftCommandMask, deviceLeftCommandMask | deviceRightCommandMask, .maskCommand)
        case 54:
            pair = (deviceRightCommandMask, deviceLeftCommandMask | deviceRightCommandMask, .maskCommand)
        case 63:
            return flags.contains(.maskSecondaryFn)
        default:
            return nil
        }

        guard let spec = pair else { return nil }
        let hasDeviceBits = ((raw | prevRaw) & spec.pairMask) != 0
        if hasDeviceBits {
            return (raw & spec.deviceMask) != 0
        }
        return flags.contains(spec.genericFlag)
    }
}

public final class KeystrokeMonitor: ObservableObject, @unchecked Sendable {
    public static let shared = KeystrokeMonitor()

    @Published public private(set) var status: MonitorStatus = .disabled
    @Published public private(set) var isListening: Bool = false
    @Published public private(set) var hasAccessibilityPermission: Bool = false
    @Published public private(set) var hasInputMonitoringPermission: Bool = false

    public let telemetrySubject = PassthroughSubject<KeystrokeTelemetry, Never>()

    /// A release that arrived while its press classification was deferred; flushed
    /// (in order) once the press has been classified and played.
    private struct DeferredRelease {
        let group: KeyGroup
        let keyCode: UInt16
        let settings: SettingsSnapshot
        let timestamp: TimeInterval
        let expectedGeneration: UInt64?
    }

    private struct PendingDeferredPress: Sendable {
        let id: UInt64
        let epoch: UInt64
        let group: KeyGroup
        let settings: SettingsSnapshot
        let timestamp: TimeInterval
        let expectedGeneration: UInt64?
        var isCompleted: Bool = false
        var pressResult: VelocityResult? = nil
        var deferredReleases: [DeferredRelease] = []
    }

    private let classificationQueue = DispatchQueue(
        label: "com.klickr.velocity-classification",
        qos: .userInteractive
    )

    private let stateLock = NSLock()
    private var keyStateTracker = KeyStateTracker()
    private var lastPressTierByKeyCode: [UInt16: VelocityTier] = [:]
    private var trackerEpoch: UInt64 = 0
    private var nextDeferredPressId: UInt64 = 0
    private var pendingDeferredPressesByKeyCode: [UInt16: [PendingDeferredPress]] = [:]
    private var frontmostBundleId: String?
    private var frontmostAppName: String = "Current App"
    private var cachedStatus: MonitorStatus = .disabled
    private var cachedListening = false
    private var cachedMicInUse = false
    private var cachedAXPermission = false
    private var cachedIMPermission = false
    private var lastLocalKeyDownTimestamp: TimeInterval = -1
    private var lastLocalKeyDownCode: UInt16 = .max
    private var tapErrorMessage: String?

    private let lifecycleLock = NSLock()
    private var isStarted = false
    private var tapGeneration: UInt64 = 0
    private var desiredTapEnabled = true
    private var tapThread: Thread?
    private var tapRunLoop: CFRunLoop?
    private var eventTap: CFMachPort?
    private var runLoopSource: CFRunLoopSource?
    private var globalMonitor: Any?
    private var localMonitor: Any?
    private var permissionRetryTimer: Timer?
    private var secureInputPollTimer: Timer?
    private var cancellables = Set<AnyCancellable>()
    private var workspaceObserver: NSObjectProtocol?
    private var wakeObserver: NSObjectProtocol?
    private var sessionResignObserver: NSObjectProtocol?
    private var screensSleepObserver: NSObjectProtocol?
    private var appActiveObserver: NSObjectProtocol?

    private init() {}

    deinit {
        let wsCenter = NSWorkspace.shared.notificationCenter
        if let obs = workspaceObserver { wsCenter.removeObserver(obs) }
        if let obs = wakeObserver { wsCenter.removeObserver(obs) }
        if let obs = sessionResignObserver { wsCenter.removeObserver(obs) }
        if let obs = screensSleepObserver { wsCenter.removeObserver(obs) }
        if let obs = appActiveObserver {
            NotificationCenter.default.removeObserver(obs)
        }
    }

    private static let axTrustedCheckOptionPromptKey = "AXTrustedCheckOptionPrompt"

    public static func isAccessibilityGranted() -> Bool {
        let options: NSDictionary = [axTrustedCheckOptionPromptKey: false]
        return AXIsProcessTrustedWithOptions(options)
    }

    public static func isInputMonitoringGranted() -> Bool {
        CGPreflightListenEventAccess()
    }

    // Let the system's listen-access preflight and actual event tap determine
    // readiness. Do not prompt for both privacy grants on a fresh install.
    public static func canAttemptListening(accessibility: Bool, inputMonitoring: Bool) -> Bool {
        inputMonitoring || accessibility
    }

    public static func requestAccessibilityPermission() {
        let options: NSDictionary = [axTrustedCheckOptionPromptKey: true]
        _ = AXIsProcessTrustedWithOptions(options)
        openAccessibilitySettings()
    }

    public static func requestInputMonitoringPermission() {
        _ = CGRequestListenEventAccess()
        openInputMonitoringSettings()
    }

    public static func needsRestartForPermissions(
        accessibility: Bool,
        inputMonitoring: Bool,
        hasActiveTap: Bool
    ) -> Bool {
        accessibility && inputMonitoring && !hasActiveTap
    }

    public var hasActiveTap: Bool {
        lifecycleLock.lock()
        defer { lifecycleLock.unlock() }
        return eventTap != nil
    }

    public static func openAccessibilitySettings() {
        if let url = URL(string: "x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility") {
            NSWorkspace.shared.open(url)
        }
    }

    public static func openInputMonitoringSettings() {
        if let url = URL(string: "x-apple.systempreferences:com.apple.preference.security?Privacy_ListenEvent") {
            NSWorkspace.shared.open(url)
        }
    }

    public static func shouldTapBeEnabled(for status: MonitorStatus) -> Bool {
        switch status {
        case .disabled, .pausedMicActive, .pausedExcludedApp, .pausedSecureInput:
            // Secure input included: password-field keycodes are not received at
            // all while paused. The 1s secure-input poll re-enables the tap when
            // secure input ends.
            return false
        case .active, .permissionRequired, .error:
            return true
        }
    }

    /// Pure status resolution. When `CGEvent.tapCreate` fails for a non-permission
    /// reason with an explicit `tapErrorMessage` and no fallback, reports `.error`.
    /// When the tap is absent and not starting (including when both permissions are
    /// granted and macOS requires a relaunch), reports `.permissionRequired` so
    /// `PopoverView` can display the Restart Required card.
    public static func resolveMonitorStatus(
        isEnabled: Bool,
        hasTap: Bool,
        hasFallback: Bool,
        accessibility: Bool,
        inputMonitoring: Bool,
        micActive: Bool,
        secureInput: Bool,
        excludedAppName: String?,
        tapErrorMessage: String?,
        isTapStarting: Bool = false
    ) -> MonitorStatus {
        if !isEnabled {
            return .disabled
        }
        if let tapErrorMessage, !hasTap && !hasFallback && !isTapStarting {
            return .error(tapErrorMessage)
        }
        if !hasTap && !isTapStarting {
            return .permissionRequired(accessibility: accessibility, inputMonitoring: inputMonitoring)
        }
        if !hasTap && isTapStarting && !(accessibility && inputMonitoring) {
            return .permissionRequired(accessibility: accessibility, inputMonitoring: inputMonitoring)
        }
        if micActive {
            return .pausedMicActive
        }
        if secureInput {
            return .pausedSecureInput
        }
        if let excludedAppName {
            return .pausedExcludedApp(appName: excludedAppName)
        }
        return .active
    }

    /// Converts a `CGEventGetTimestamp` nanosecond value onto `ProcessInfo.processInfo.systemUptime`
    /// when on the same monotonic uptime clock base, falling back cleanly if synthetic or skewed.
    public static func resolveEventTimestamp(cgTimestampNs: UInt64, fallbackNow: TimeInterval) -> TimeInterval {
        guard cgTimestampNs > 0 else { return fallbackNow }
        let seconds = Double(cgTimestampNs) / 1_000_000_000.0
        return resolveEventTimestamp(seconds: seconds, fallbackNow: fallbackNow)
    }

    public static func resolveEventTimestamp(seconds: TimeInterval, fallbackNow: TimeInterval) -> TimeInterval {
        guard seconds.isFinite, seconds > 0 else { return fallbackNow }
        let lag = fallbackNow - seconds
        if lag >= -0.05 && lag <= 1.0 {
            return seconds
        }
        return fallbackNow
    }

    public static func isExcludedApp(bundleId: String?, excludedBundleIds: [String]) -> Bool {
        guard let bundleId = bundleId?.trimmingCharacters(in: .whitespacesAndNewlines),
              !bundleId.isEmpty else {
            return false
        }
        return excludedBundleIds.contains(bundleId)
    }

    private final class TapCallbackContext {
        unowned let monitor: KeystrokeMonitor
        let generation: UInt64

        init(monitor: KeystrokeMonitor, generation: UInt64) {
            self.monitor = monitor
            self.generation = generation
        }
    }

    public func start() {
        lifecycleLock.lock()
        guard !isStarted else {
            lifecycleLock.unlock()
            refreshPermissionsAndStatus()
            return
        }
        isStarted = true
        lifecycleLock.unlock()

        let snapshot = AppSettings.shared.snapshot()
        AccelerometerReader.shared.updatePowerState(isEnabled: snapshot.isEnabled, velocityMode: snapshot.velocityMode)
        resetTrackerState()
        updateFrontmostAppCache(NSWorkspace.shared.frontmostApplication)
        registerObservers()
        refreshPermissionsAndStatus()
    }

    public func stop() {
        lifecycleLock.lock()
        guard isStarted else {
            lifecycleLock.unlock()
            return
        }
        isStarted = false
        tapGeneration &+= 1
        desiredTapEnabled = false
        let wsObs = workspaceObserver
        let wkObs = wakeObserver
        let sessionResignObs = sessionResignObserver
        let screensSleepObs = screensSleepObserver
        let activeObs = appActiveObserver
        workspaceObserver = nil
        wakeObserver = nil
        sessionResignObserver = nil
        screensSleepObserver = nil
        appActiveObserver = nil
        let runLoop = tapRunLoop
        tapRunLoop = nil
        tapThread = nil
        eventTap = nil
        runLoopSource = nil
        lifecycleLock.unlock()

        DispatchQueue.main.async { [weak self] in
            guard let self = self else { return }
            self.lifecycleLock.lock()
            let timer = self.permissionRetryTimer
            self.permissionRetryTimer = nil
            let secureTimer = self.secureInputPollTimer
            self.secureInputPollTimer = nil
            self.lifecycleLock.unlock()
            timer?.invalidate()
            secureTimer?.invalidate()
            self.removeNSEventFallbacksOnMain()
            self.cancellables.removeAll()
        }

        if let obs = wsObs {
            NSWorkspace.shared.notificationCenter.removeObserver(obs)
        }
        if let obs = wkObs {
            NSWorkspace.shared.notificationCenter.removeObserver(obs)
        }
        if let obs = sessionResignObs {
            NSWorkspace.shared.notificationCenter.removeObserver(obs)
        }
        if let obs = screensSleepObs {
            NSWorkspace.shared.notificationCenter.removeObserver(obs)
        }
        if let obs = activeObs {
            NotificationCenter.default.removeObserver(obs)
        }

        if let runLoop = runLoop {
            CFRunLoopPerformBlock(runLoop, CFRunLoopMode.commonModes.rawValue) {
                CFRunLoopStop(runLoop)
            }
            CFRunLoopWakeUp(runLoop)
        }

        SoundEngine.shared.invalidateQueuedPlayback()

        stateLock.lock()
        trackerEpoch &+= 1
        keyStateTracker.reset()
        lastPressTierByKeyCode.removeAll()
        pendingDeferredPressesByKeyCode.removeAll()
        lastLocalKeyDownTimestamp = -1
        lastLocalKeyDownCode = .max
        tapErrorMessage = nil
        let lastAX = cachedAXPermission
        let lastIM = cachedIMPermission
        stateLock.unlock()

        publishState(status: .disabled, isListening: false, ax: lastAX, im: lastIM)
    }

    public func refreshPermissionsAndStatus() {
        let ax = Self.isAccessibilityGranted()
        let im = Self.isInputMonitoringGranted()

        lifecycleLock.lock()
        let started = isStarted
        let hasTap = eventTap != nil
        lifecycleLock.unlock()

        if started && !hasTap {
            if Self.canAttemptListening(accessibility: ax, inputMonitoring: im) {
                attemptStartEventTapThread()
            } else {
                // Keep Test and pack previews usable without requesting input access.
                startPermissionRetryTimer()
            }
        } else if hasTap {
            stopPermissionRetryTimer()
        }

        refreshEffectiveStatus(accessibilityOverride: ax, inputMonitoringOverride: im)
    }

    public func refreshEffectiveStatus() {
        refreshEffectiveStatus(accessibilityOverride: nil, inputMonitoringOverride: nil)
    }

    private func refreshEffectiveStatus(
        accessibilityOverride: Bool?,
        inputMonitoringOverride: Bool?
    ) {
        let ax = accessibilityOverride ?? Self.isAccessibilityGranted()
        let im = inputMonitoringOverride ?? Self.isInputMonitoringGranted()
        let settings = AppSettings.shared.snapshot()

        lifecycleLock.lock()
        let hasTap = eventTap != nil
        let hasFallback = globalMonitor != nil || localMonitor != nil
        let isTapStarting = tapThread != nil && eventTap == nil
        lifecycleLock.unlock()

        stateLock.lock()
        let bundleId = frontmostBundleId
        let appName = frontmostAppName
        let errorMessage = tapErrorMessage
        let micInUse = cachedMicInUse
        stateLock.unlock()

        let micActive = settings.autoMuteOnMic && micInUse
        let secureInput = IsSecureEventInputEnabled()
        let excludedAppName = Self.isExcludedApp(bundleId: bundleId, excludedBundleIds: settings.excludedBundleIds)
            ? appName
            : nil

        let nextStatus = Self.resolveMonitorStatus(
            isEnabled: settings.isEnabled,
            hasTap: hasTap,
            hasFallback: hasFallback,
            accessibility: ax,
            inputMonitoring: im,
            micActive: micActive,
            secureInput: secureInput,
            excludedAppName: excludedAppName,
            tapErrorMessage: errorMessage,
            isTapStarting: isTapStarting
        )

        stateLock.lock()
        let previousStatus = cachedStatus
        stateLock.unlock()

        switch nextStatus {
        case .disabled, .pausedMicActive, .pausedSecureInput, .pausedExcludedApp:
            resetTrackerState()
            // Pause the 800 Hz sensor alongside the tap, and drop any clicks
            // still queued in the audio engine from before the pause.
            AccelerometerReader.shared.setMonitorPaused(true)
            if previousStatus != nextStatus {
                SoundEngine.shared.invalidateQueuedPlayback()
            }
        case .active, .permissionRequired, .error:
            AccelerometerReader.shared.setMonitorPaused(false)
        }

        // Poll while enabled (not only while already in secure input) so entry
        // into a password field is detected — and the tap disabled — without
        // waiting for a keystroke, and exit re-enables the tap within ~1s.
        if settings.isEnabled {
            startSecureInputPollTimer()
        } else {
            stopSecureInputPollTimer()
        }

        let shouldEnableTap = Self.shouldTapBeEnabled(for: nextStatus)
        syncEventTapEnabledState(shouldEnable: shouldEnableTap)

        let listening = settings.isEnabled && (hasTap || hasFallback)
        publishState(status: nextStatus, isListening: listening, ax: ax, im: im)
    }

    private func syncEventTapEnabledState(shouldEnable: Bool) {
        lifecycleLock.lock()
        desiredTapEnabled = shouldEnable
        let tap = isStarted ? eventTap : nil
        lifecycleLock.unlock()

        guard let tap else { return }
        let currentlyEnabled = CGEvent.tapIsEnabled(tap: tap)
        if shouldEnable && !currentlyEnabled {
            CGEvent.tapEnable(tap: tap, enable: true)
        } else if !shouldEnable && currentlyEnabled {
            CGEvent.tapEnable(tap: tap, enable: false)
        }
    }

    private func registerObservers() {
        let wsObs = NSWorkspace.shared.notificationCenter.addObserver(
            forName: NSWorkspace.didActivateApplicationNotification,
            object: nil,
            queue: .main
        ) { [weak self] notification in
            let app = notification.userInfo?[NSWorkspace.applicationUserInfoKey] as? NSRunningApplication
            self?.updateFrontmostAppCache(app ?? NSWorkspace.shared.frontmostApplication)
            self?.refreshEffectiveStatus()
        }

        let wkObs = NSWorkspace.shared.notificationCenter.addObserver(
            forName: NSWorkspace.didWakeNotification,
            object: nil,
            queue: .main
        ) { [weak self] _ in
            self?.handleSystemWake()
        }

        let sessionResignObs = NSWorkspace.shared.notificationCenter.addObserver(
            forName: NSWorkspace.sessionDidResignActiveNotification,
            object: nil,
            queue: .main
        ) { [weak self] _ in
            self?.handleSessionOrScreenInactive()
        }

        let screensSleepObs = NSWorkspace.shared.notificationCenter.addObserver(
            forName: NSWorkspace.screensDidSleepNotification,
            object: nil,
            queue: .main
        ) { [weak self] _ in
            self?.handleSessionOrScreenInactive()
        }

        let activeObs = NotificationCenter.default.addObserver(
            forName: NSApplication.didBecomeActiveNotification,
            object: nil,
            queue: .main
        ) { [weak self] _ in
            self?.refreshPermissionsAndStatus()
        }

        lifecycleLock.lock()
        workspaceObserver = wsObs
        wakeObserver = wkObs
        sessionResignObserver = sessionResignObs
        screensSleepObserver = screensSleepObs
        appActiveObserver = activeObs
        lifecycleLock.unlock()

        DispatchQueue.main.async { [weak self] in
            guard let self = self else { return }

            AudioActivityMonitor.shared.$isMicrophoneInUse
                .receive(on: DispatchQueue.main)
                .sink { [weak self] inUse in
                    guard let self = self else { return }
                    self.stateLock.lock()
                    self.cachedMicInUse = inUse
                    self.stateLock.unlock()
                    self.refreshEffectiveStatus()
                }
                .store(in: &self.cancellables)

            AppSettings.shared.$isEnabled
                .receive(on: DispatchQueue.main)
                .sink { [weak self] enabled in
                    let snap = AppSettings.shared.snapshot()
                    AccelerometerReader.shared.updatePowerState(isEnabled: enabled, velocityMode: snap.velocityMode)
                    if !enabled {
                        self?.resetTrackerState()
                    }
                    self?.refreshEffectiveStatus()
                }
                .store(in: &self.cancellables)

            AppSettings.shared.$velocityMode
                .dropFirst()
                .receive(on: DispatchQueue.main)
                .sink { mode in
                    let snap = AppSettings.shared.snapshot()
                    AccelerometerReader.shared.updatePowerState(isEnabled: snap.isEnabled, velocityMode: mode)
                }
                .store(in: &self.cancellables)

            AppSettings.shared.$autoMuteOnMic
                .receive(on: DispatchQueue.main)
                .sink { [weak self] _ in
                    self?.refreshEffectiveStatus()
                }
                .store(in: &self.cancellables)

            AppSettings.shared.$excludedBundleIds
                .receive(on: DispatchQueue.main)
                .sink { [weak self] _ in
                    self?.refreshEffectiveStatus()
                }
                .store(in: &self.cancellables)
        }
    }

    private func updateFrontmostAppCache(_ app: NSRunningApplication?) {
        let bundleId = app?.bundleIdentifier
        let name = app?.localizedName ?? bundleId ?? "Current App"
        stateLock.lock()
        frontmostBundleId = bundleId
        frontmostAppName = name
        stateLock.unlock()
    }

    private func handleSystemWake() {
        resetTrackerState()
        updateFrontmostAppCache(NSWorkspace.shared.frontmostApplication)
        AudioActivityMonitor.shared.refreshNow()
        refreshPermissionsAndStatus()
    }

    private func handleSessionOrScreenInactive() {
        resetTrackerState()
        SoundEngine.shared.invalidateQueuedPlayback()
    }

    private func resetTrackerState() {
        let currentFlags = Self.currentModifierFlags()
        stateLock.lock()
        trackerEpoch &+= 1
        keyStateTracker.reset(initialModifierFlags: currentFlags)
        lastPressTierByKeyCode.removeAll()
        pendingDeferredPressesByKeyCode.removeAll()
        stateLock.unlock()
    }

    private func resetTrackerStateIfNeeded() {
        let currentFlags = Self.currentModifierFlags()
        stateLock.lock()
        let needsReset = !keyStateTracker.pressedKeys.isEmpty
            || !lastPressTierByKeyCode.isEmpty
            || !pendingDeferredPressesByKeyCode.isEmpty
        if needsReset {
            trackerEpoch &+= 1
            keyStateTracker.reset(initialModifierFlags: currentFlags)
            lastPressTierByKeyCode.removeAll()
            pendingDeferredPressesByKeyCode.removeAll()
        }
        stateLock.unlock()
    }

    private static func currentModifierFlags() -> CGEventFlags {
        CGEventSource.flagsState(.hidSystemState)
    }

    private func startSecureInputPollTimer() {
        DispatchQueue.main.async { [weak self] in
            guard let self = self else { return }
            self.lifecycleLock.lock()
            let shouldStart = self.isStarted && self.secureInputPollTimer == nil
            self.lifecycleLock.unlock()
            guard shouldStart else { return }

            let timer = Timer.scheduledTimer(withTimeInterval: 1.0, repeats: true) { [weak self] _ in
                guard let self = self else { return }
                let secureInput = IsSecureEventInputEnabled()
                self.stateLock.lock()
                let current = self.cachedStatus
                self.stateLock.unlock()
                if (current == .active && secureInput)
                    || (current == .pausedSecureInput && !secureInput) {
                    self.refreshEffectiveStatus()
                }
            }

            self.lifecycleLock.lock()
            if self.isStarted && self.secureInputPollTimer == nil {
                self.secureInputPollTimer = timer
            } else {
                timer.invalidate()
            }
            self.lifecycleLock.unlock()
        }
    }

    private func stopSecureInputPollTimer() {
        DispatchQueue.main.async { [weak self] in
            guard let self = self else { return }
            self.lifecycleLock.lock()
            let timer = self.secureInputPollTimer
            self.secureInputPollTimer = nil
            self.lifecycleLock.unlock()
            timer?.invalidate()
        }
    }

    private func attemptStartEventTapThread() {
        lifecycleLock.lock()
        guard isStarted, eventTap == nil, tapThread == nil else {
            lifecycleLock.unlock()
            return
        }

        tapGeneration &+= 1
        let generation = tapGeneration
        let thread = Thread { [weak self] in
            self?.runEventTapLoop(generation: generation)
        }
        thread.name = "com.klickr.keystroke-tap"
        thread.qualityOfService = .userInteractive
        tapThread = thread
        lifecycleLock.unlock()

        thread.start()
    }

    private func runEventTapLoop(generation: UInt64) {
        autoreleasepool {
            let mask = (CGEventMask(1) << CGEventType.keyDown.rawValue)
                | (CGEventMask(1) << CGEventType.keyUp.rawValue)
                | (CGEventMask(1) << CGEventType.flagsChanged.rawValue)

            let callbackContext = TapCallbackContext(monitor: self, generation: generation)
            withExtendedLifetime(callbackContext) {
                let userInfo = Unmanaged.passUnretained(callbackContext).toOpaque()

                guard let tap = CGEvent.tapCreate(
                    tap: .cgSessionEventTap,
                    place: .headInsertEventTap,
                    options: .listenOnly,
                    eventsOfInterest: mask,
                    callback: { _, type, event, refcon -> Unmanaged<CGEvent>? in
                        guard let refcon = refcon else {
                            return Unmanaged.passUnretained(event)
                        }
                        let ctx = Unmanaged<TapCallbackContext>.fromOpaque(refcon).takeUnretainedValue()
                        ctx.monitor.handleCGEvent(type: type, event: event, generation: ctx.generation)
                        return Unmanaged.passUnretained(event)
                    },
                    userInfo: userInfo
                ) else {
                    lifecycleLock.lock()
                    let isCurrent = isStarted && tapGeneration == generation
                    if isCurrent {
                        tapThread = nil
                    }
                    lifecycleLock.unlock()

                    if isCurrent {
                        installNSEventFallbacksIfNeeded()
                        startPermissionRetryTimer()
                        refreshEffectiveStatus()
                    }
                    return
                }

                let source = CFMachPortCreateRunLoopSource(kCFAllocatorDefault, tap, 0)
                guard let runLoop = CFRunLoopGetCurrent() else {
                    CGEvent.tapEnable(tap: tap, enable: false)
                    CFMachPortInvalidate(tap)
                    lifecycleLock.lock()
                    let isCurrent = isStarted && tapGeneration == generation
                    if isCurrent {
                        tapThread = nil
                    }
                    lifecycleLock.unlock()
                    if isCurrent {
                        stateLock.lock()
                        tapErrorMessage = "Failed to initialize event tap run loop"
                        stateLock.unlock()
                        installNSEventFallbacksIfNeeded()
                        refreshEffectiveStatus()
                    }
                    return
                }

                lifecycleLock.lock()
                guard isStarted && tapGeneration == generation else {
                    lifecycleLock.unlock()
                    CGEvent.tapEnable(tap: tap, enable: false)
                    CFMachPortInvalidate(tap)
                    return
                }
                eventTap = tap
                runLoopSource = source
                tapRunLoop = runLoop
                lifecycleLock.unlock()

                stateLock.lock()
                tapErrorMessage = nil
                stateLock.unlock()

                // Tear down any temporary NSEvent fallback as soon as the authoritative CGEventTap attaches.
                DispatchQueue.main.async { [weak self] in
                    self?.removeNSEventFallbacksOnMain()
                }
                stopPermissionRetryTimer()

                if let source = source {
                    CFRunLoopAddSource(runLoop, source, .commonModes)
                }
                DispatchQueue.main.async { [weak self] in
                    self?.refreshEffectiveStatus()
                }

                CFRunLoopRun()

                // Always tear down this thread's own tap/source; only clear shared refs if still current.
                CGEvent.tapEnable(tap: tap, enable: false)
                if let source = source {
                    CFRunLoopRemoveSource(runLoop, source, .commonModes)
                }
                CFMachPortInvalidate(tap)
                lifecycleLock.lock()
                if tapGeneration == generation {
                    eventTap = nil
                    runLoopSource = nil
                    tapRunLoop = nil
                    tapThread = nil
                }
                lifecycleLock.unlock()
            }
        }
    }

    private func ensureEventTapEnabled() {
        lifecycleLock.lock()
        let shouldEnable = isStarted && desiredTapEnabled
        let tap = eventTap
        lifecycleLock.unlock()

        guard shouldEnable, let tap = tap, !CGEvent.tapIsEnabled(tap: tap) else { return }
        CGEvent.tapEnable(tap: tap, enable: true)
    }

    private func installNSEventFallbacksIfNeeded() {
        DispatchQueue.main.async { [weak self] in
            guard let self = self else { return }

            self.lifecycleLock.lock()
            let shouldInstall = self.isStarted && self.eventTap == nil
            let needsGlobal = self.globalMonitor == nil
            let needsLocal = self.localMonitor == nil
            self.lifecycleLock.unlock()

            guard shouldInstall else { return }

            let mask: NSEvent.EventTypeMask = [.keyDown, .keyUp, .flagsChanged]

            if needsGlobal {
                let gm = NSEvent.addGlobalMonitorForEvents(matching: mask) { [weak self] event in
                    self?.handleNSEvent(event)
                }
                self.lifecycleLock.lock()
                if self.eventTap == nil && self.isStarted {
                    self.globalMonitor = gm
                } else if let gm = gm {
                    NSEvent.removeMonitor(gm)
                }
                self.lifecycleLock.unlock()
            }

            if needsLocal {
                let lm = NSEvent.addLocalMonitorForEvents(matching: mask) { [weak self] event in
                    self?.handleNSEvent(event)
                    return event
                }
                self.lifecycleLock.lock()
                if self.eventTap == nil && self.isStarted {
                    self.localMonitor = lm
                } else if let lm = lm {
                    NSEvent.removeMonitor(lm)
                }
                self.lifecycleLock.unlock()
            }

            self.refreshEffectiveStatus()
        }
    }

    private func removeNSEventFallbacksOnMain() {
        lifecycleLock.lock()
        let gm = globalMonitor
        let lm = localMonitor
        globalMonitor = nil
        localMonitor = nil
        lifecycleLock.unlock()

        if let gm = gm {
            NSEvent.removeMonitor(gm)
        }
        if let lm = lm {
            NSEvent.removeMonitor(lm)
        }
    }

    private func startPermissionRetryTimer() {
        DispatchQueue.main.async { [weak self] in
            guard let self = self else { return }

            self.lifecycleLock.lock()
            let shouldStart = self.isStarted && self.eventTap == nil && self.permissionRetryTimer == nil
            self.lifecycleLock.unlock()
            guard shouldStart else { return }

            let timer = Timer.scheduledTimer(withTimeInterval: 2.0, repeats: true) { [weak self] _ in
                self?.refreshPermissionsAndStatus()
            }

            self.lifecycleLock.lock()
            if self.isStarted && self.eventTap == nil {
                self.permissionRetryTimer = timer
            } else {
                timer.invalidate()
            }
            self.lifecycleLock.unlock()
        }
    }

    private func stopPermissionRetryTimer() {
        DispatchQueue.main.async { [weak self] in
            guard let self = self else { return }
            self.lifecycleLock.lock()
            let timer = self.permissionRetryTimer
            self.permissionRetryTimer = nil
            self.lifecycleLock.unlock()
            timer?.invalidate()
        }
    }

    private func handleCGEvent(type: CGEventType, event: CGEvent, generation: UInt64) {
        lifecycleLock.lock()
        let tapValid = isStarted && tapGeneration == generation && eventTap != nil
        let shouldListen = desiredTapEnabled
        lifecycleLock.unlock()

        guard tapValid else { return }

        if type == .tapDisabledByTimeout || type == .tapDisabledByUserInput {
            resetTrackerState()
            if shouldListen {
                ensureEventTapEnabled()
            }
            return
        }

        guard shouldListen else { return }

        let keyCode = UInt16(event.getIntegerValueField(.keyboardEventKeycode))
        let isAutoRepeat = event.getIntegerValueField(.keyboardEventAutorepeat) == 1
        let flags = event.flags
        let fallbackNow = ProcessInfo.processInfo.systemUptime
        let timestamp = Self.resolveEventTimestamp(cgTimestampNs: event.timestamp, fallbackNow: fallbackNow)

        processEvent(
            type: type,
            keyCode: keyCode,
            isAutoRepeat: isAutoRepeat,
            flags: flags,
            timestamp: timestamp,
            expectedGeneration: generation
        )
    }

    /// NSEvent fallback / popover audition may only process events while the
    /// effective status is a listening one — not while muted or paused
    /// (mic / secure input / excluded app), where events are dropped unread.
    private func shouldProcessFallbackEvent() -> Bool {
        guard isMonitorStarted() else { return false }
        stateLock.lock()
        let current = cachedStatus
        stateLock.unlock()
        return Self.shouldTapBeEnabled(for: current)
    }

    /// Ensures pre-TCC audition still fires when `AppDelegate`'s popover keyDown monitor
    /// consumes a keystroke to suppress `NSBeep()` before `localMonitor` sees it.
    public func handleLocalAuditionKeyDown(
        keyCode: UInt16,
        isAutoRepeat: Bool,
        modifierFlags: NSEvent.ModifierFlags,
        eventTimestamp: TimeInterval
    ) {
        guard !hasActiveTap, shouldProcessFallbackEvent() else { return }
        guard shouldProcessLocalKeyDown(keyCode: keyCode, eventTimestamp: eventTimestamp) else { return }
        let cgFlags = CGEventFlags(rawValue: UInt64(modifierFlags.rawValue))
        let fallbackNow = ProcessInfo.processInfo.systemUptime
        let timestamp = Self.resolveEventTimestamp(seconds: eventTimestamp, fallbackNow: fallbackNow)
        processEvent(type: .keyDown, keyCode: keyCode, isAutoRepeat: isAutoRepeat, flags: cgFlags, timestamp: timestamp)
    }

    func shouldProcessLocalKeyDown(keyCode: UInt16, eventTimestamp: TimeInterval) -> Bool {
        stateLock.lock()
        defer { stateLock.unlock() }
        if eventTimestamp > 0 && lastLocalKeyDownTimestamp == eventTimestamp && lastLocalKeyDownCode == keyCode {
            return false
        }
        lastLocalKeyDownTimestamp = eventTimestamp
        lastLocalKeyDownCode = keyCode
        return true
    }

    private func handleNSEvent(_ event: NSEvent) {
        guard shouldProcessFallbackEvent() else { return }
        let type: CGEventType
        let isAutoRepeat: Bool
        switch event.type {
        case .keyDown:
            guard shouldProcessLocalKeyDown(keyCode: event.keyCode, eventTimestamp: event.timestamp) else {
                return
            }
            type = .keyDown
            isAutoRepeat = event.isARepeat
        case .keyUp:
            type = .keyUp
            isAutoRepeat = false
        case .flagsChanged:
            type = .flagsChanged
            isAutoRepeat = false
        default:
            return
        }

        let cgFlags = CGEventFlags(rawValue: UInt64(event.modifierFlags.rawValue))
        let fallbackNow = ProcessInfo.processInfo.systemUptime
        let timestamp = Self.resolveEventTimestamp(seconds: event.timestamp, fallbackNow: fallbackNow)
        processEvent(type: type, keyCode: event.keyCode, isAutoRepeat: isAutoRepeat, flags: cgFlags, timestamp: timestamp)
    }

    private func isMonitorStarted(expectedGeneration: UInt64? = nil) -> Bool {
        lifecycleLock.lock()
        defer { lifecycleLock.unlock() }
        guard isStarted else { return false }
        if let expectedGeneration {
            return tapGeneration == expectedGeneration
        }
        return true
    }

    private func processEvent(
        type: CGEventType,
        keyCode: UInt16,
        isAutoRepeat: Bool,
        flags: CGEventFlags,
        timestamp: TimeInterval,
        expectedGeneration: UInt64? = nil
    ) {
        guard isMonitorStarted(expectedGeneration: expectedGeneration) else { return }
        // Capture the current generation even for fallback events so a deferred
        // press cannot play into a later stop/start session.
        let generation: UInt64
        if let expectedGeneration {
            generation = expectedGeneration
        } else {
            lifecycleLock.lock()
            generation = tapGeneration
            lifecycleLock.unlock()
        }
        let settings = AppSettings.shared.snapshot()
        guard settings.isEnabled else { return }

        stateLock.lock()
        let micInUse = cachedMicInUse
        stateLock.unlock()

        if settings.autoMuteOnMic && micInUse {
            resetTrackerStateIfNeeded()
            scheduleStatusRefreshIfNeeded(expected: .pausedMicActive)
            return
        }

        if IsSecureEventInputEnabled() {
            resetTrackerStateIfNeeded()
            scheduleStatusRefreshIfNeeded(expected: .pausedSecureInput)
            return
        }

        stateLock.lock()
        let bundleId = frontmostBundleId
        let appName = frontmostAppName
        stateLock.unlock()

        if Self.isExcludedApp(bundleId: bundleId, excludedBundleIds: settings.excludedBundleIds) {
            resetTrackerStateIfNeeded()
            scheduleStatusRefreshIfNeeded(expected: .pausedExcludedApp(appName: appName))
            return
        }

        stateLock.lock()
        let decision: KeyEventDecision?
        switch type {
        case .keyDown:
            decision = keyStateTracker.handleKeyDown(
                keyCode: keyCode,
                isAutoRepeat: isAutoRepeat,
                playKeyRepeat: settings.playKeyRepeat
            )
        case .keyUp:
            decision = keyStateTracker.handleKeyUp(
                keyCode: keyCode,
                releaseEnabled: settings.releaseEnabled
            )
        case .flagsChanged:
            decision = keyStateTracker.handleFlagsChanged(
                keyCode: keyCode,
                flags: flags,
                playModifierKeys: settings.playModifierKeys,
                releaseEnabled: settings.releaseEnabled
            )
        default:
            decision = nil
        }

        guard let decision = decision else {
            stateLock.unlock()
            return
        }

        let rememberedPressTier = (decision.phase == .release) ? lastPressTierByKeyCode.removeValue(forKey: keyCode) : nil
        stateLock.unlock()

        // If we previously paused in secure input or another app, restore active status immediately.
        scheduleStatusRefreshIfNeeded(expected: .active)

        guard decision.shouldPlay else { return }

        let group = KeyGroup.from(keyCode: keyCode)

        if decision.phase == .release {
            // A release that beats its deferred press classification is queued
            // and flushed right after the press, preserving press/release order
            // and the remembered press tier.
            stateLock.lock()
            var attachedToPendingPress = false
            if var queue = pendingDeferredPressesByKeyCode[keyCode], !queue.isEmpty {
                queue[queue.count - 1].deferredReleases.append(
                    DeferredRelease(
                        group: group,
                        keyCode: keyCode,
                        settings: settings,
                        timestamp: timestamp,
                        expectedGeneration: generation
                    )
                )
                pendingDeferredPressesByKeyCode[keyCode] = queue
                attachedToPendingPress = true
            }
            stateLock.unlock()
            if attachedToPendingPress {
                return
            }
            emitPlay(
                group: group,
                phase: .release,
                tier: rememberedPressTier ?? .medium,
                keyCode: keyCode,
                volumeMultiplier: 1.0,
                impactG: nil,
                sourceDescription: "Release",
                settings: settings,
                timestamp: timestamp,
                expectedGeneration: generation
            )
            return
        }

        // Accelerometer mode with a live sensor: defer classification ~10ms so
        // the post-impact samples inside the lookahead window exist before the
        // peak is read. Cadence/fixed modes (and sensor-unavailable fallback)
        // classify immediately with no added latency.
        if settings.velocityMode == .accelerometer
            && AccelerometerReader.shared.isHardwareSensorActive {
            stateLock.lock()
            nextDeferredPressId &+= 1
            let pressId = nextDeferredPressId
            let pressEpoch = trackerEpoch
            pendingDeferredPressesByKeyCode[keyCode, default: []].append(
                PendingDeferredPress(
                    id: pressId,
                    epoch: pressEpoch,
                    group: group,
                    settings: settings,
                    timestamp: timestamp,
                    expectedGeneration: generation
                )
            )
            stateLock.unlock()

            let delay = AccelerometerReader.classificationDelay(
                eventTimestamp: timestamp,
                now: ProcessInfo.processInfo.systemUptime
            )
            let isRepeat = decision.isRepeat
            classificationQueue.asyncAfter(deadline: .now() + delay) { [weak self] in
                self?.completeDeferredPress(
                    pressId: pressId,
                    epoch: pressEpoch,
                    keyCode: keyCode,
                    group: group,
                    isRepeat: isRepeat,
                    settings: settings,
                    timestamp: timestamp,
                    expectedGeneration: generation
                )
            }
            return
        }

        let result = VelocityClassifier.shared.classify(
            timestamp: timestamp,
            keyCode: keyCode,
            keyGroup: group,
            mode: settings.velocityMode,
            settings: settings,
            isRepeat: decision.isRepeat
        )
        stateLock.lock()
        lastPressTierByKeyCode[keyCode] = result.tier
        stateLock.unlock()

        emitPlay(
            group: group,
            phase: .press,
            tier: result.tier,
            keyCode: keyCode,
            volumeMultiplier: result.volumeMultiplier,
            impactG: result.impactG,
            sourceDescription: result.sourceDescription,
            settings: settings,
            timestamp: timestamp,
            expectedGeneration: generation
        )
    }

    private func isTrackerEpochCurrent(_ epoch: UInt64) -> Bool {
        stateLock.lock()
        defer { stateLock.unlock() }
        return trackerEpoch == epoch
    }

    private func completeDeferredPress(
        pressId: UInt64,
        epoch: UInt64,
        keyCode: UInt16,
        group: KeyGroup,
        isRepeat: Bool,
        settings: SettingsSnapshot,
        timestamp: TimeInterval,
        expectedGeneration: UInt64?
    ) {
        // Re-check lifecycle, epoch, and pause gates before classifying so a
        // pause/resume inside the 10ms window never pollutes cadence or pending state.
        guard isMonitorStarted(expectedGeneration: expectedGeneration),
              isTrackerEpochCurrent(epoch) else {
            if isTrackerEpochCurrent(epoch) {
                finishDeferredPress(pressId: pressId, epoch: epoch, keyCode: keyCode, pressResult: nil)
            }
            return
        }
        guard isPlayableNow() else {
            finishDeferredPress(pressId: pressId, epoch: epoch, keyCode: keyCode, pressResult: nil)
            return
        }

        let result = VelocityClassifier.shared.classify(
            timestamp: timestamp,
            keyCode: keyCode,
            keyGroup: group,
            mode: settings.velocityMode,
            settings: settings,
            isRepeat: isRepeat
        )
        finishDeferredPress(pressId: pressId, epoch: epoch, keyCode: keyCode, pressResult: result)
    }

    private func finishDeferredPress(
        pressId: UInt64,
        epoch: UInt64,
        keyCode: UInt16,
        pressResult: VelocityResult?
    ) {
        stateLock.lock()
        guard trackerEpoch == epoch,
              var queue = pendingDeferredPressesByKeyCode[keyCode],
              let index = queue.firstIndex(where: { $0.id == pressId }) else {
            stateLock.unlock()
            return
        }

        queue[index].isCompleted = true
        queue[index].pressResult = pressResult

        var drained: [PendingDeferredPress] = []
        while let first = queue.first, first.isCompleted {
            drained.append(queue.removeFirst())
        }

        if queue.isEmpty {
            pendingDeferredPressesByKeyCode.removeValue(forKey: keyCode)
            if let last = drained.last, let result = last.pressResult, last.deferredReleases.isEmpty {
                lastPressTierByKeyCode[keyCode] = result.tier
            }
        } else {
            pendingDeferredPressesByKeyCode[keyCode] = queue
        }
        stateLock.unlock()

        for record in drained {
            guard isTrackerEpochCurrent(epoch) else { return }
            guard let result = record.pressResult else { continue }
            emitPlay(
                group: record.group,
                phase: .press,
                tier: result.tier,
                keyCode: keyCode,
                volumeMultiplier: result.volumeMultiplier,
                impactG: result.impactG,
                sourceDescription: result.sourceDescription,
                settings: record.settings,
                timestamp: record.timestamp,
                expectedGeneration: record.expectedGeneration
            )
            for release in record.deferredReleases {
                guard isTrackerEpochCurrent(epoch) else { return }
                emitPlay(
                    group: release.group,
                    phase: .release,
                    tier: result.tier,
                    keyCode: release.keyCode,
                    volumeMultiplier: 1.0,
                    impactG: nil,
                    sourceDescription: "Release",
                    settings: release.settings,
                    timestamp: release.timestamp,
                    expectedGeneration: release.expectedGeneration
                )
            }
        }
    }

    /// Fresh pause-gate check used when a deferred press reaches play time.
    private func isPlayableNow() -> Bool {
        let fresh = AppSettings.shared.snapshot()
        guard fresh.isEnabled else { return false }

        stateLock.lock()
        let micInUse = cachedMicInUse
        let bundleId = frontmostBundleId
        stateLock.unlock()

        if fresh.autoMuteOnMic && micInUse {
            return false
        }
        if IsSecureEventInputEnabled() {
            return false
        }
        if Self.isExcludedApp(bundleId: bundleId, excludedBundleIds: fresh.excludedBundleIds) {
            return false
        }
        return true
    }

    private func emitPlay(
        group: KeyGroup,
        phase: KeyPhase,
        tier: VelocityTier,
        keyCode: UInt16,
        volumeMultiplier: Double,
        impactG: Double?,
        sourceDescription: String,
        settings: SettingsSnapshot,
        timestamp: TimeInterval,
        expectedGeneration: UInt64?
    ) {
        guard isMonitorStarted(expectedGeneration: expectedGeneration) else { return }

        SoundEngine.shared.play(
            group: group,
            phase: phase,
            tier: tier,
            keyCode: keyCode,
            volumeMultiplier: volumeMultiplier,
            settings: settings
        )

        let telemetry = KeystrokeTelemetry(
            keyGroup: group,
            keyCode: keyCode,
            phase: phase,
            velocityTier: tier,
            volumeMultiplier: volumeMultiplier,
            impactG: impactG,
            timestamp: timestamp,
            sourceDescription: sourceDescription
        )

        DispatchQueue.main.async { [weak self] in
            self?.telemetrySubject.send(telemetry)
        }
    }

    private func scheduleStatusRefreshIfNeeded(expected: MonitorStatus) {
        stateLock.lock()
        let current = cachedStatus
        stateLock.unlock()

        guard current != expected else { return }
        if case .permissionRequired = current, expected == .active {
            return
        }
        DispatchQueue.main.async { [weak self] in
            self?.refreshEffectiveStatus()
        }
    }

    private func publishState(status nextStatus: MonitorStatus, isListening nextListening: Bool, ax: Bool, im: Bool) {
        stateLock.lock()
        let changed = cachedStatus != nextStatus
            || cachedListening != nextListening
            || cachedAXPermission != ax
            || cachedIMPermission != im
        guard changed else {
            stateLock.unlock()
            return
        }
        cachedStatus = nextStatus
        cachedListening = nextListening
        cachedAXPermission = ax
        cachedIMPermission = im
        stateLock.unlock()

        DispatchQueue.main.async { [weak self] in
            guard let self = self else { return }
            if self.hasAccessibilityPermission != ax {
                self.hasAccessibilityPermission = ax
            }
            if self.hasInputMonitoringPermission != im {
                self.hasInputMonitoringPermission = im
            }
            if self.isListening != nextListening {
                self.isListening = nextListening
            }
            if self.status != nextStatus {
                self.status = nextStatus
            }
        }
    }
}
