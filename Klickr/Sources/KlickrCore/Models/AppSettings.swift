import AppKit
import Carbon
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
    public let hotkeyKeyCode: UInt32
    public let hotkeyModifiers: UInt32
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
        hotkeyKeyCode: UInt32 = AppSettings.defaultHotkeyKeyCode,
        hotkeyModifiers: UInt32 = AppSettings.defaultHotkeyModifiers,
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
        self.hotkeyKeyCode = hotkeyKeyCode
        self.hotkeyModifiers = hotkeyModifiers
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
    public static let defaultHotkeyKeyCode: UInt32 = UInt32(kVK_ANSI_M) // 46
    public static let defaultHotkeyModifiers: UInt32 = UInt32(cmdKey | shiftKey)
    public static let supportedHotkeyModifierMask: UInt32 = UInt32(cmdKey | shiftKey | optionKey | controlKey)
    public static let requiredHotkeyModifierMask: UInt32 = UInt32(cmdKey | optionKey | controlKey)

    private let defaults: UserDefaults
    private let managesSystemService: Bool
    private let snapshotLock = NSLock()
    private var cachedSnapshot: SettingsSnapshot
    private var isSyncingLaunchAtLogin = false
    private var isUpdatingHotkeyPair = false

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
        static let hotkeyKeyCode = "hotkeyKeyCode"
        static let hotkeyModifiers = "hotkeyModifiers"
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

    @Published public var hotkeyKeyCode: UInt32 {
        didSet {
            let sanitized = Self.sanitizeHotkeyKeyCode(hotkeyKeyCode)
            if sanitized != hotkeyKeyCode {
                hotkeyKeyCode = sanitized
                return
            }
            guard !isUpdatingHotkeyPair else { return }
            defaults.set(Int(sanitized), forKey: Keys.hotkeyKeyCode)
            commitSnapshot()
        }
    }

    @Published public var hotkeyModifiers: UInt32 {
        didSet {
            let sanitized = Self.sanitizeHotkeyModifiers(hotkeyModifiers)
            if sanitized != hotkeyModifiers {
                hotkeyModifiers = sanitized
                return
            }
            guard !isUpdatingHotkeyPair else { return }
            defaults.set(Int(sanitized), forKey: Keys.hotkeyModifiers)
            commitSnapshot()
        }
    }

    public var hotkeyDisplayString: String {
        Self.hotkeyDisplayString(keyCode: hotkeyKeyCode, modifiers: hotkeyModifiers)
    }

    public var isDefaultHotkey: Bool {
        hotkeyKeyCode == Self.defaultHotkeyKeyCode && hotkeyModifiers == Self.defaultHotkeyModifiers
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
        let initialHotkeyKeyCode: UInt32 = {
            guard let raw = userDefaults.object(forKey: Keys.hotkeyKeyCode) as? NSNumber else {
                return Self.defaultHotkeyKeyCode
            }
            let intVal = raw.intValue
            guard intVal >= 0, let code = UInt32(exactly: intVal) else {
                return Self.defaultHotkeyKeyCode
            }
            return Self.sanitizeHotkeyKeyCode(code)
        }()
        let initialHotkeyModifiers: UInt32 = {
            guard let raw = userDefaults.object(forKey: Keys.hotkeyModifiers) as? NSNumber else {
                return Self.defaultHotkeyModifiers
            }
            let intVal = raw.intValue
            guard intVal >= 0, let mods = UInt32(exactly: intVal) else {
                return Self.defaultHotkeyModifiers
            }
            return Self.sanitizeHotkeyModifiers(mods)
        }()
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
        self.hotkeyKeyCode = initialHotkeyKeyCode
        self.hotkeyModifiers = initialHotkeyModifiers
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
            hotkeyKeyCode: initialHotkeyKeyCode,
            hotkeyModifiers: initialHotkeyModifiers,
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

    public func setHotkey(keyCode: UInt32, modifiers: UInt32) {
        let sanitizedCode = Self.sanitizeHotkeyKeyCode(keyCode)
        let sanitizedMods = Self.sanitizeHotkeyModifiers(modifiers)
        guard hotkeyKeyCode != sanitizedCode || hotkeyModifiers != sanitizedMods else {
            return
        }

        isUpdatingHotkeyPair = true
        hotkeyKeyCode = sanitizedCode
        hotkeyModifiers = sanitizedMods
        isUpdatingHotkeyPair = false

        defaults.set(Int(sanitizedCode), forKey: Keys.hotkeyKeyCode)
        defaults.set(Int(sanitizedMods), forKey: Keys.hotkeyModifiers)
        commitSnapshot()
    }

    public func resetHotkey() {
        setHotkey(keyCode: Self.defaultHotkeyKeyCode, modifiers: Self.defaultHotkeyModifiers)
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
        resetHotkey()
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
            hotkeyKeyCode: hotkeyKeyCode,
            hotkeyModifiers: hotkeyModifiers,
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

    // MARK: - Hotkey Formatting & Sanitization

    public static func sanitizeHotkeyKeyCode(_ keyCode: UInt32) -> UInt32 {
        guard keyCode <= 127, !isModifierKeyCode(UInt16(keyCode)) else {
            return defaultHotkeyKeyCode
        }
        return keyCode
    }

    public static func sanitizeHotkeyModifiers(_ modifiers: UInt32) -> UInt32 {
        let masked = modifiers & supportedHotkeyModifierMask
        guard (masked & requiredHotkeyModifierMask) != 0 else {
            return defaultHotkeyModifiers
        }
        return masked
    }

    public static func isModifierKeyCode(_ keyCode: UInt16) -> Bool {
        (54...63).contains(keyCode)
    }

    public static func carbonModifiers(from flags: NSEvent.ModifierFlags) -> UInt32 {
        var result: UInt32 = 0
        if flags.contains(.control) { result |= UInt32(controlKey) }
        if flags.contains(.option)  { result |= UInt32(optionKey) }
        if flags.contains(.command) { result |= UInt32(cmdKey) }
        if flags.contains(.shift)   { result |= UInt32(shiftKey) }
        return result
    }

    public static func cocoaModifierFlags(from carbonModifiers: UInt32) -> NSEvent.ModifierFlags {
        var flags: NSEvent.ModifierFlags = []
        if (carbonModifiers & UInt32(controlKey)) != 0 { flags.insert(.control) }
        if (carbonModifiers & UInt32(optionKey)) != 0  { flags.insert(.option) }
        if (carbonModifiers & UInt32(cmdKey)) != 0     { flags.insert(.command) }
        if (carbonModifiers & UInt32(shiftKey)) != 0   { flags.insert(.shift) }
        return flags
    }

    /// Formats a Carbon hotkey pair into compact macOS shortcut notation (e.g. "⌘⇧M", "⌃⌥K").
    public static func hotkeyDisplayString(keyCode: UInt32, modifiers: UInt32) -> String {
        var prefix = ""
        if (modifiers & UInt32(controlKey)) != 0 { prefix += "⌃" }
        if (modifiers & UInt32(optionKey)) != 0  { prefix += "⌥" }
        if (modifiers & UInt32(cmdKey)) != 0     { prefix += "⌘" }
        if (modifiers & UInt32(shiftKey)) != 0   { prefix += "⇧" }
        return prefix + keyDisplayName(for: keyCode)
    }

    public static func keyDisplayName(for keyCode: UInt32) -> String {
        switch Int(keyCode) {
        case kVK_ANSI_A: return "A"
        case kVK_ANSI_B: return "B"
        case kVK_ANSI_C: return "C"
        case kVK_ANSI_D: return "D"
        case kVK_ANSI_E: return "E"
        case kVK_ANSI_F: return "F"
        case kVK_ANSI_G: return "G"
        case kVK_ANSI_H: return "H"
        case kVK_ANSI_I: return "I"
        case kVK_ANSI_J: return "J"
        case kVK_ANSI_K: return "K"
        case kVK_ANSI_L: return "L"
        case kVK_ANSI_M: return "M"
        case kVK_ANSI_N: return "N"
        case kVK_ANSI_O: return "O"
        case kVK_ANSI_P: return "P"
        case kVK_ANSI_Q: return "Q"
        case kVK_ANSI_R: return "R"
        case kVK_ANSI_S: return "S"
        case kVK_ANSI_T: return "T"
        case kVK_ANSI_U: return "U"
        case kVK_ANSI_V: return "V"
        case kVK_ANSI_W: return "W"
        case kVK_ANSI_X: return "X"
        case kVK_ANSI_Y: return "Y"
        case kVK_ANSI_Z: return "Z"
        case kVK_ANSI_0: return "0"
        case kVK_ANSI_1: return "1"
        case kVK_ANSI_2: return "2"
        case kVK_ANSI_3: return "3"
        case kVK_ANSI_4: return "4"
        case kVK_ANSI_5: return "5"
        case kVK_ANSI_6: return "6"
        case kVK_ANSI_7: return "7"
        case kVK_ANSI_8: return "8"
        case kVK_ANSI_9: return "9"
        case kVK_ANSI_Minus: return "-"
        case kVK_ANSI_Equal: return "="
        case kVK_ANSI_LeftBracket: return "["
        case kVK_ANSI_RightBracket: return "]"
        case kVK_ANSI_Backslash: return "\\"
        case kVK_ANSI_Semicolon: return ";"
        case kVK_ANSI_Quote: return "'"
        case kVK_ANSI_Comma: return ","
        case kVK_ANSI_Period: return "."
        case kVK_ANSI_Slash: return "/"
        case kVK_ANSI_Grave: return "`"
        case kVK_Space: return "Space"
        case kVK_Return: return "↩"
        case kVK_ANSI_KeypadEnter: return "⌤"
        case kVK_Tab: return "⇥"
        case kVK_Delete: return "⌫"
        case kVK_ForwardDelete: return "⌦"
        case kVK_Escape: return "⎋"
        case kVK_LeftArrow: return "←"
        case kVK_RightArrow: return "→"
        case kVK_DownArrow: return "↓"
        case kVK_UpArrow: return "↑"
        case kVK_Home: return "↖"
        case kVK_End: return "↘"
        case kVK_PageUp: return "⇞"
        case kVK_PageDown: return "⇟"
        case kVK_F1: return "F1"
        case kVK_F2: return "F2"
        case kVK_F3: return "F3"
        case kVK_F4: return "F4"
        case kVK_F5: return "F5"
        case kVK_F6: return "F6"
        case kVK_F7: return "F7"
        case kVK_F8: return "F8"
        case kVK_F9: return "F9"
        case kVK_F10: return "F10"
        case kVK_F11: return "F11"
        case kVK_F12: return "F12"
        case kVK_F13: return "F13"
        case kVK_F14: return "F14"
        case kVK_F15: return "F15"
        case kVK_F16: return "F16"
        case kVK_F17: return "F17"
        case kVK_F18: return "F18"
        case kVK_F19: return "F19"
        case kVK_F20: return "F20"
        case kVK_ANSI_Keypad0: return "Num0"
        case kVK_ANSI_Keypad1: return "Num1"
        case kVK_ANSI_Keypad2: return "Num2"
        case kVK_ANSI_Keypad3: return "Num3"
        case kVK_ANSI_Keypad4: return "Num4"
        case kVK_ANSI_Keypad5: return "Num5"
        case kVK_ANSI_Keypad6: return "Num6"
        case kVK_ANSI_Keypad7: return "Num7"
        case kVK_ANSI_Keypad8: return "Num8"
        case kVK_ANSI_Keypad9: return "Num9"
        case kVK_ANSI_KeypadDecimal: return "Num."
        case kVK_ANSI_KeypadMultiply: return "Num*"
        case kVK_ANSI_KeypadPlus: return "Num+"
        case kVK_ANSI_KeypadDivide: return "Num/"
        case kVK_ANSI_KeypadMinus: return "Num-"
        case kVK_ANSI_KeypadEquals: return "Num="
        case kVK_ANSI_KeypadClear: return "⌧"
        default: return "Key(\(keyCode))"
        }
    }

    public static func menuKeyEquivalent(for keyCode: UInt32) -> String {
        if Int(keyCode) == kVK_Space {
            return " "
        }
        let label = keyDisplayName(for: keyCode)
        guard label.utf8.count == 1,
              let scalar = label.unicodeScalars.first,
              scalar.value >= 0x21 && scalar.value <= 0x7E else {
            return ""
        }
        return label.lowercased()
    }
}
