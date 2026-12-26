import Foundation
import Combine
import ServiceManagement

public enum VelocityMode: String, CaseIterable, Codable, Sendable {
    case accelerometer = "accelerometer"
    case cadence = "cadence"
    case fixed = "fixed"

    public var displayName: String {
        switch self {
        case .accelerometer: return "Accelerometer (Apple Silicon)"
        case .cadence: return "Adaptive Cadence"
        case .fixed: return "Fixed Medium"
        }
    }
}

public struct SettingsSnapshot: Sendable, Equatable {
    public let isEnabled: Bool
    public let volume: Double
    public let selectedPackId: String
    public let velocityMode: VelocityMode
    public let sensitivity: Double
    public let toneBalance: Double
    public let releaseEnabled: Bool
    public let releaseVolume: Double
    public let spatialAudio: Bool
    public let spatialWidth: Double
    public let reverbMix: Double
    public let pitchVariation: Bool
    public let playModifierKeys: Bool
    public let playKeyRepeat: Bool
    public let autoMuteOnMic: Bool
    public let hotkeyEnabled: Bool
    public let excludedBundleIds: [String]
    public let softThresholdG: Double
    public let mediumThresholdG: Double
    public let hardThresholdG: Double
    public let launchAtLogin: Bool

    public init(
        isEnabled: Bool,
        volume: Double,
        selectedPackId: String,
        velocityMode: VelocityMode,
        sensitivity: Double,
        toneBalance: Double,
        releaseEnabled: Bool,
        releaseVolume: Double,
        spatialAudio: Bool,
        spatialWidth: Double,
        reverbMix: Double,
        pitchVariation: Bool,
        playModifierKeys: Bool,
        playKeyRepeat: Bool,
        autoMuteOnMic: Bool,
        hotkeyEnabled: Bool,
        excludedBundleIds: [String],
        softThresholdG: Double,
        mediumThresholdG: Double,
        hardThresholdG: Double,
        launchAtLogin: Bool
    ) {
        self.isEnabled = isEnabled
        self.volume = volume
        self.selectedPackId = selectedPackId
        self.velocityMode = velocityMode
        self.sensitivity = sensitivity
        self.toneBalance = toneBalance
        self.releaseEnabled = releaseEnabled
        self.releaseVolume = releaseVolume
        self.spatialAudio = spatialAudio
        self.spatialWidth = spatialWidth
        self.reverbMix = reverbMix
        self.pitchVariation = pitchVariation
        self.playModifierKeys = playModifierKeys
        self.playKeyRepeat = playKeyRepeat
        self.autoMuteOnMic = autoMuteOnMic
        self.hotkeyEnabled = hotkeyEnabled
        self.excludedBundleIds = excludedBundleIds
        self.softThresholdG = softThresholdG
        self.mediumThresholdG = mediumThresholdG
        self.hardThresholdG = hardThresholdG
        self.launchAtLogin = launchAtLogin
    }
}

public final class AppSettings: ObservableObject, @unchecked Sendable {
    public static let shared = AppSettings()

    public static let defaultPackId = "holy-panda"
    public static let defaultVolume = 0.80
    public static let defaultSensitivity = 1.0
    public static let defaultToneBalance = 0.0
    public static let defaultReleaseVolume = 0.55
    public static let defaultSpatialWidth = 0.6
    public static let defaultReverbMix = 0.0
    public static let defaultSoftThresholdG = 0.012
    public static let defaultMediumThresholdG = 0.028
    public static let defaultHardThresholdG = 0.055

    private let defaults: UserDefaults
    private let managesSystemService: Bool
    private let snapshotLock = NSLock()
    private var cachedSnapshot: SettingsSnapshot
    private var isSyncingLaunchAtLogin = false

    private enum Keys {
        static let isEnabled = "isEnabled"
        static let volume = "volume"
        static let selectedPackId = "selectedPackId"
        static let velocityMode = "velocityMode"
        static let sensitivity = "sensitivity"
        static let toneBalance = "toneBalance"
        static let releaseEnabled = "releaseEnabled"
        static let releaseVolume = "releaseVolume"
        static let spatialAudio = "spatialAudio"
        static let spatialWidth = "spatialWidth"
        static let reverbMix = "reverbMix"
        static let pitchVariation = "pitchVariation"
        static let playModifierKeys = "playModifierKeys"
        static let playKeyRepeat = "playKeyRepeat"
        static let autoMuteOnMic = "autoMuteOnMic"
        static let hotkeyEnabled = "hotkeyEnabled"
        static let excludedBundleIds = "excludedBundleIds"
        static let softThresholdG = "softThresholdG"
        static let mediumThresholdG = "mediumThresholdG"
        static let hardThresholdG = "hardThresholdG"
    }

    @Published public var isEnabled: Bool {
        didSet {
            defaults.set(isEnabled, forKey: Keys.isEnabled)
            commitSnapshot()
        }
    }

    @Published public var volume: Double {
        didSet {
            let clamped = Self.clamp(volume, to: 0.0...1.0, fallback: Self.defaultVolume)
            if clamped != volume {
                volume = clamped
                return
            }
            defaults.set(clamped, forKey: Keys.volume)
            commitSnapshot()
        }
    }

    @Published public var selectedPackId: String {
        didSet {
            let trimmed = selectedPackId.trimmingCharacters(in: .whitespacesAndNewlines)
            let resolved = trimmed.isEmpty ? Self.defaultPackId : trimmed
            if resolved != selectedPackId {
                selectedPackId = resolved
                return
            }
            defaults.set(resolved, forKey: Keys.selectedPackId)
            commitSnapshot()
        }
    }

    @Published public var velocityMode: VelocityMode {
        didSet {
            defaults.set(velocityMode.rawValue, forKey: Keys.velocityMode)
            commitSnapshot()
        }
    }

    @Published public var sensitivity: Double {
        didSet {
            let clamped = Self.clamp(sensitivity, to: 0.4...2.0, fallback: Self.defaultSensitivity)
            if clamped != sensitivity {
                sensitivity = clamped
                return
            }
            defaults.set(clamped, forKey: Keys.sensitivity)
            commitSnapshot()
        }
    }

    @Published public var toneBalance: Double {
        didSet {
            let clamped = Self.clamp(toneBalance, to: -1.0...1.0, fallback: Self.defaultToneBalance)
            if clamped != toneBalance {
                toneBalance = clamped
                return
            }
            defaults.set(clamped, forKey: Keys.toneBalance)
            commitSnapshot()
        }
    }

    @Published public var releaseEnabled: Bool {
        didSet {
            defaults.set(releaseEnabled, forKey: Keys.releaseEnabled)
            commitSnapshot()
        }
    }

    @Published public var releaseVolume: Double {
        didSet {
            let clamped = Self.clamp(releaseVolume, to: 0.0...1.0, fallback: Self.defaultReleaseVolume)
            if clamped != releaseVolume {
                releaseVolume = clamped
                return
            }
            defaults.set(clamped, forKey: Keys.releaseVolume)
            commitSnapshot()
        }
    }

    @Published public var spatialAudio: Bool {
        didSet {
            defaults.set(spatialAudio, forKey: Keys.spatialAudio)
            commitSnapshot()
        }
    }

    @Published public var spatialWidth: Double {
        didSet {
            let clamped = Self.clamp(spatialWidth, to: 0.0...1.0, fallback: Self.defaultSpatialWidth)
            if clamped != spatialWidth {
                spatialWidth = clamped
                return
            }
            defaults.set(clamped, forKey: Keys.spatialWidth)
            commitSnapshot()
        }
    }

    @Published public var reverbMix: Double {
        didSet {
            let clamped = Self.clamp(reverbMix, to: 0.0...0.25, fallback: Self.defaultReverbMix)
            if clamped != reverbMix {
                reverbMix = clamped
                return
            }
            defaults.set(clamped, forKey: Keys.reverbMix)
            commitSnapshot()
        }
    }

    @Published public var pitchVariation: Bool {
        didSet {
            defaults.set(pitchVariation, forKey: Keys.pitchVariation)
            commitSnapshot()
        }
    }

    @Published public var playModifierKeys: Bool {
        didSet {
            defaults.set(playModifierKeys, forKey: Keys.playModifierKeys)
            commitSnapshot()
        }
    }

    @Published public var playKeyRepeat: Bool {
        didSet {
            defaults.set(playKeyRepeat, forKey: Keys.playKeyRepeat)
            commitSnapshot()
        }
    }

    @Published public var autoMuteOnMic: Bool {
        didSet {
            defaults.set(autoMuteOnMic, forKey: Keys.autoMuteOnMic)
            commitSnapshot()
        }
    }

    @Published public var hotkeyEnabled: Bool {
        didSet {
            defaults.set(hotkeyEnabled, forKey: Keys.hotkeyEnabled)
            commitSnapshot()
        }
    }

    @Published public var excludedBundleIds: [String] {
        didSet {
            let normalized = Self.normalizeBundleIds(excludedBundleIds)
            if normalized != excludedBundleIds {
                excludedBundleIds = normalized
                return
            }
            defaults.set(normalized, forKey: Keys.excludedBundleIds)
            commitSnapshot()
        }
    }

    @Published public var softThresholdG: Double {
        didSet {
            let clamped = Self.clamp(softThresholdG, to: 0.002...0.200, fallback: Self.defaultSoftThresholdG)
            if clamped != softThresholdG {
                softThresholdG = clamped
                return
            }
            defaults.set(clamped, forKey: Keys.softThresholdG)
            commitSnapshot()
        }
    }

    @Published public var mediumThresholdG: Double {
        didSet {
            let clamped = Self.clamp(mediumThresholdG, to: 0.005...0.350, fallback: Self.defaultMediumThresholdG)
            if clamped != mediumThresholdG {
                mediumThresholdG = clamped
                return
            }
            defaults.set(clamped, forKey: Keys.mediumThresholdG)
            commitSnapshot()
        }
    }

    @Published public var hardThresholdG: Double {
        didSet {
            let clamped = Self.clamp(hardThresholdG, to: 0.010...0.500, fallback: Self.defaultHardThresholdG)
            if clamped != hardThresholdG {
                hardThresholdG = clamped
                return
            }
            defaults.set(clamped, forKey: Keys.hardThresholdG)
            commitSnapshot()
        }
    }

    @Published public var launchAtLogin: Bool {
        didSet {
            if !isSyncingLaunchAtLogin && managesSystemService {
                updateLaunchAtLogin(enabled: launchAtLogin)
            }
            commitSnapshot()
        }
    }

    @Published public private(set) var lastLaunchAtLoginError: String? = nil

    public init(userDefaults: UserDefaults = .standard, managesSystemService: Bool? = nil) {
        self.defaults = userDefaults
        let shouldManageSystem = managesSystemService ?? (userDefaults === UserDefaults.standard)
        self.managesSystemService = shouldManageSystem

        let initialEnabled = userDefaults.object(forKey: Keys.isEnabled) == nil ? true : userDefaults.bool(forKey: Keys.isEnabled)
        let initialVolume = userDefaults.object(forKey: Keys.volume) == nil
            ? Self.defaultVolume
            : Self.clamp(userDefaults.double(forKey: Keys.volume), to: 0.0...1.0, fallback: Self.defaultVolume)

        let rawPackId = userDefaults.string(forKey: Keys.selectedPackId)?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
        let initialPackId = rawPackId.isEmpty ? Self.defaultPackId : rawPackId

        let savedMode = userDefaults.string(forKey: Keys.velocityMode) ?? VelocityMode.accelerometer.rawValue
        let initialMode = VelocityMode(rawValue: savedMode) ?? .accelerometer

        let initialSensitivity = userDefaults.object(forKey: Keys.sensitivity) == nil
            ? Self.defaultSensitivity
            : Self.clamp(userDefaults.double(forKey: Keys.sensitivity), to: 0.4...2.0, fallback: Self.defaultSensitivity)
        let initialToneBalance = userDefaults.object(forKey: Keys.toneBalance) == nil
            ? Self.defaultToneBalance
            : Self.clamp(userDefaults.double(forKey: Keys.toneBalance), to: -1.0...1.0, fallback: Self.defaultToneBalance)
        let initialReleaseEnabled = userDefaults.object(forKey: Keys.releaseEnabled) == nil ? true : userDefaults.bool(forKey: Keys.releaseEnabled)
        let initialReleaseVolume = userDefaults.object(forKey: Keys.releaseVolume) == nil
            ? Self.defaultReleaseVolume
            : Self.clamp(userDefaults.double(forKey: Keys.releaseVolume), to: 0.0...1.0, fallback: Self.defaultReleaseVolume)
        let initialSpatialAudio = userDefaults.object(forKey: Keys.spatialAudio) == nil ? true : userDefaults.bool(forKey: Keys.spatialAudio)
        let initialSpatialWidth = userDefaults.object(forKey: Keys.spatialWidth) == nil
            ? Self.defaultSpatialWidth
            : Self.clamp(userDefaults.double(forKey: Keys.spatialWidth), to: 0.0...1.0, fallback: Self.defaultSpatialWidth)
        let initialReverbMix = userDefaults.object(forKey: Keys.reverbMix) == nil
            ? Self.defaultReverbMix
            : Self.clamp(userDefaults.double(forKey: Keys.reverbMix), to: 0.0...0.25, fallback: Self.defaultReverbMix)
        let initialPitchVariation = userDefaults.object(forKey: Keys.pitchVariation) == nil ? true : userDefaults.bool(forKey: Keys.pitchVariation)
        let initialPlayModifierKeys = userDefaults.object(forKey: Keys.playModifierKeys) == nil ? true : userDefaults.bool(forKey: Keys.playModifierKeys)
        let initialPlayKeyRepeat = userDefaults.object(forKey: Keys.playKeyRepeat) == nil ? false : userDefaults.bool(forKey: Keys.playKeyRepeat)
        let initialAutoMuteOnMic = userDefaults.object(forKey: Keys.autoMuteOnMic) == nil ? true : userDefaults.bool(forKey: Keys.autoMuteOnMic)
        let initialHotkeyEnabled = userDefaults.object(forKey: Keys.hotkeyEnabled) == nil ? true : userDefaults.bool(forKey: Keys.hotkeyEnabled)
        let initialExcluded = Self.normalizeBundleIds(userDefaults.stringArray(forKey: Keys.excludedBundleIds) ?? [])
        let initialSoftG = userDefaults.object(forKey: Keys.softThresholdG) == nil
            ? Self.defaultSoftThresholdG
            : Self.clamp(userDefaults.double(forKey: Keys.softThresholdG), to: 0.002...0.200, fallback: Self.defaultSoftThresholdG)
        let initialMediumG = userDefaults.object(forKey: Keys.mediumThresholdG) == nil
            ? Self.defaultMediumThresholdG
            : Self.clamp(userDefaults.double(forKey: Keys.mediumThresholdG), to: 0.005...0.350, fallback: Self.defaultMediumThresholdG)
        let initialHardG = userDefaults.object(forKey: Keys.hardThresholdG) == nil
            ? Self.defaultHardThresholdG
            : Self.clamp(userDefaults.double(forKey: Keys.hardThresholdG), to: 0.010...0.500, fallback: Self.defaultHardThresholdG)
        let initialLaunchAtLogin = shouldManageSystem ? Self.readSystemLaunchAtLogin() : false

        self.isEnabled = initialEnabled
        self.volume = initialVolume
        self.selectedPackId = initialPackId
        self.velocityMode = initialMode
        self.sensitivity = initialSensitivity
        self.toneBalance = initialToneBalance
        self.releaseEnabled = initialReleaseEnabled
        self.releaseVolume = initialReleaseVolume
        self.spatialAudio = initialSpatialAudio
        self.spatialWidth = initialSpatialWidth
        self.reverbMix = initialReverbMix
        self.pitchVariation = initialPitchVariation
        self.playModifierKeys = initialPlayModifierKeys
        self.playKeyRepeat = initialPlayKeyRepeat
        self.autoMuteOnMic = initialAutoMuteOnMic
        self.hotkeyEnabled = initialHotkeyEnabled
        self.excludedBundleIds = initialExcluded
        self.softThresholdG = initialSoftG
        self.mediumThresholdG = initialMediumG
        self.hardThresholdG = initialHardG
        self.launchAtLogin = initialLaunchAtLogin

        self.cachedSnapshot = SettingsSnapshot(
            isEnabled: initialEnabled,
            volume: initialVolume,
            selectedPackId: initialPackId,
            velocityMode: initialMode,
            sensitivity: initialSensitivity,
            toneBalance: initialToneBalance,
            releaseEnabled: initialReleaseEnabled,
            releaseVolume: initialReleaseVolume,
            spatialAudio: initialSpatialAudio,
            spatialWidth: initialSpatialWidth,
            reverbMix: initialReverbMix,
            pitchVariation: initialPitchVariation,
            playModifierKeys: initialPlayModifierKeys,
            playKeyRepeat: initialPlayKeyRepeat,
            autoMuteOnMic: initialAutoMuteOnMic,
            hotkeyEnabled: initialHotkeyEnabled,
            excludedBundleIds: initialExcluded,
            softThresholdG: initialSoftG,
            mediumThresholdG: initialMediumG,
            hardThresholdG: initialHardG,
            launchAtLogin: initialLaunchAtLogin
        )
    }

    public func snapshot() -> SettingsSnapshot {
        snapshotLock.lock()
        defer { snapshotLock.unlock() }
        return cachedSnapshot
    }

    public func resetCalibration() {
        sensitivity = Self.defaultSensitivity
        softThresholdG = Self.defaultSoftThresholdG
        mediumThresholdG = Self.defaultMediumThresholdG
        hardThresholdG = Self.defaultHardThresholdG
    }

    /// Resets audio, feel, and rule preferences to factory defaults while keeping macOS Login Item
    /// registration untouched.
    public func resetAllDefaults() {
        isEnabled = true
        volume = Self.defaultVolume
        selectedPackId = Self.defaultPackId
        velocityMode = .accelerometer
        resetCalibration()
        toneBalance = Self.defaultToneBalance
        releaseEnabled = true
        releaseVolume = Self.defaultReleaseVolume
        spatialAudio = true
        spatialWidth = Self.defaultSpatialWidth
        reverbMix = Self.defaultReverbMix
        pitchVariation = true
        playModifierKeys = true
        playKeyRepeat = false
        autoMuteOnMic = true
        hotkeyEnabled = true
        excludedBundleIds = []
    }

    public func toggleExclusion(bundleId: String) {
        let trimmed = bundleId.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else { return }

        var updated = excludedBundleIds
        if let index = updated.firstIndex(of: trimmed) {
            updated.remove(at: index)
        } else {
            updated.append(trimmed)
        }
        excludedBundleIds = Self.normalizeBundleIds(updated)
    }

    static let launchAtLoginApprovalMessage = "Approve Klickr in System Settings → General → Login Items."

    static func nextLaunchAtLoginError(current: String?, isEnabled: Bool, isNotRegistered: Bool, requiresApproval: Bool) -> String? {
        if isEnabled || isNotRegistered {
            return nil
        }
        if requiresApproval {
            return launchAtLoginApprovalMessage
        }
        return current
    }

    public func syncLaunchAtLoginStatus() {
        guard managesSystemService else { return }
        let statusIsEnabled: Bool
        let statusIsNotRegistered: Bool
        let requiresApproval: Bool
        if #available(macOS 13.0, *) {
            let status = SMAppService.mainApp.status
            statusIsEnabled = (status == .enabled)
            statusIsNotRegistered = (status == .notRegistered)
            requiresApproval = (status == .requiresApproval)
        } else {
            statusIsEnabled = false
            statusIsNotRegistered = true
            requiresApproval = false
        }
        let apply: @Sendable () -> Void = { [weak self] in
            guard let self = self else { return }
            self.isSyncingLaunchAtLogin = true
            self.launchAtLogin = statusIsEnabled
            self.isSyncingLaunchAtLogin = false
            self.lastLaunchAtLoginError = Self.nextLaunchAtLoginError(
                current: self.lastLaunchAtLoginError,
                isEnabled: statusIsEnabled,
                isNotRegistered: statusIsNotRegistered,
                requiresApproval: requiresApproval
            )
        }
        if Thread.isMainThread {
            apply()
        } else {
            DispatchQueue.main.async(execute: apply)
        }
    }

    private func commitSnapshot() {
        let next = SettingsSnapshot(
            isEnabled: isEnabled,
            volume: volume,
            selectedPackId: selectedPackId,
            velocityMode: velocityMode,
            sensitivity: sensitivity,
            toneBalance: toneBalance,
            releaseEnabled: releaseEnabled,
            releaseVolume: releaseVolume,
            spatialAudio: spatialAudio,
            spatialWidth: spatialWidth,
            reverbMix: reverbMix,
            pitchVariation: pitchVariation,
            playModifierKeys: playModifierKeys,
            playKeyRepeat: playKeyRepeat,
            autoMuteOnMic: autoMuteOnMic,
            hotkeyEnabled: hotkeyEnabled,
            excludedBundleIds: excludedBundleIds,
            softThresholdG: softThresholdG,
            mediumThresholdG: mediumThresholdG,
            hardThresholdG: hardThresholdG,
            launchAtLogin: launchAtLogin
        )
        snapshotLock.lock()
        cachedSnapshot = next
        snapshotLock.unlock()
    }

    private func updateLaunchAtLogin(enabled: Bool) {
        if #available(macOS 13.0, *) {
            do {
                if enabled {
                    try SMAppService.mainApp.register()
                } else {
                    try SMAppService.mainApp.unregister()
                }
                lastLaunchAtLoginError = nil
            } catch {
                let status = SMAppService.mainApp.status
                if status == .requiresApproval {
                    lastLaunchAtLoginError = "Approve Klickr in System Settings → General → Login Items."
                } else {
                    lastLaunchAtLoginError = "Could not update Launch at Login (\(error.localizedDescription))."
                }
                let actual = status == .enabled
                if actual != launchAtLogin {
                    isSyncingLaunchAtLogin = true
                    launchAtLogin = actual
                    isSyncingLaunchAtLogin = false
                }
            }
        }
    }

    private static func readSystemLaunchAtLogin() -> Bool {
        if #available(macOS 13.0, *) {
            return SMAppService.mainApp.status == .enabled
        }
        return false
    }

    private static func clamp(_ value: Double, to range: ClosedRange<Double>, fallback: Double) -> Double {
        guard value.isFinite else { return fallback }
        return min(max(value, range.lowerBound), range.upperBound)
    }

    private static func normalizeBundleIds(_ ids: [String]) -> [String] {
        var seen = Set<String>()
        var result: [String] = []
        for raw in ids {
            let trimmed = raw.trimmingCharacters(in: .whitespacesAndNewlines)
            guard !trimmed.isEmpty, seen.insert(trimmed).inserted else { continue }
            result.append(trimmed)
        }
        return result.sorted()
    }
}
