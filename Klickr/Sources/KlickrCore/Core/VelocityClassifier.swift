import Foundation

public struct VelocityResult: Sendable, Equatable {
    public let tier: VelocityTier
    public let volumeMultiplier: Double
    public let impactG: Double?
    public let sourceDescription: String

    public init(
        tier: VelocityTier,
        volumeMultiplier: Double,
        impactG: Double?,
        sourceDescription: String
    ) {
        self.tier = tier
        self.volumeMultiplier = volumeMultiplier
        self.impactG = impactG
        self.sourceDescription = sourceDescription
    }
}

public final class VelocityClassifier: @unchecked Sendable {
    public static let shared = VelocityClassifier()

    private let lock = NSLock()
    private var lastKeystrokeTime: TimeInterval?
    private var ewmaInterval: TimeInterval = 0.18

    public init() {}

    public func resetCadenceState() {
        lock.lock()
        lastKeystrokeTime = nil
        ewmaInterval = 0.18
        lock.unlock()
    }

    /// Classifies keystroke velocity using `AppSettings.shared.snapshot()` and `AccelerometerReader.shared`.
    public func classify(
        timestamp: TimeInterval,
        keyCode: UInt16,
        keyGroup: KeyGroup,
        mode: VelocityMode,
        isRepeat: Bool = false
    ) -> VelocityResult {
        classify(
            timestamp: timestamp,
            keyCode: keyCode,
            keyGroup: keyGroup,
            mode: mode,
            settings: AppSettings.shared.snapshot(),
            impactGOverride: nil,
            isRepeat: isRepeat
        )
    }

    /// Pure/testable velocity classification supporting deterministic `impactGOverride` injection.
    public func classify(
        timestamp: TimeInterval,
        keyCode: UInt16,
        keyGroup: KeyGroup,
        mode: VelocityMode,
        settings: SettingsSnapshot,
        impactGOverride: Double? = nil,
        isRepeat: Bool = false
    ) -> VelocityResult {
        switch mode {
        case .fixed:
            return VelocityResult(
                tier: .medium,
                volumeMultiplier: 0.72,
                impactG: nil,
                sourceDescription: "Fixed Medium"
            )

        case .accelerometer:
            let intervalForCadence = recordKeystrokeAndComputeEWMA(
                timestamp: timestamp,
                keyGroup: keyGroup,
                isRepeat: isRepeat
            )
            if let overrideG = impactGOverride {
                let sanitized = max(0.0, overrideG.isFinite ? overrideG : 0.0)
                return classifyFromImpact(impactG: sanitized, settings: settings)
            }

            let reader = AccelerometerReader.shared
            if reader.isHardwareSensorActive {
                let peakImpact = reader.getPeakImpact(near: timestamp)
                return classifyFromImpact(impactG: peakImpact, settings: settings)
            }

            return estimateFromCadence(
                ewmaInterval: intervalForCadence,
                keyGroup: keyGroup,
                sensitivity: settings.sensitivity
            )

        case .cadence:
            let intervalForCadence = recordKeystrokeAndComputeEWMA(
                timestamp: timestamp,
                keyGroup: keyGroup,
                isRepeat: isRepeat
            )
            return estimateFromCadence(
                ewmaInterval: intervalForCadence,
                keyGroup: keyGroup,
                sensitivity: settings.sensitivity
            )
        }
    }

    /// Current EWMA inter-keystroke interval in seconds (exposed for testing).
    public var currentEWMAInterval: TimeInterval {
        lock.lock()
        defer { lock.unlock() }
        return ewmaInterval
    }

    private func classifyFromImpact(impactG: Double, settings: SettingsSnapshot) -> VelocityResult {
        let sensitivity = max(0.4, min(2.0, settings.sensitivity.isFinite ? settings.sensitivity : 1.0))

        // Enforce strictly ascending base thresholds so inverted sliders never produce dead tiers.
        let baseSoft = max(0.002, settings.softThresholdG.isFinite ? settings.softThresholdG : AppSettings.defaultSoftThresholdG)
        let baseMedium = max(baseSoft + 0.002, settings.mediumThresholdG.isFinite ? settings.mediumThresholdG : AppSettings.defaultMediumThresholdG)
        let baseHard = max(baseMedium + 0.002, settings.hardThresholdG.isFinite ? settings.hardThresholdG : AppSettings.defaultHardThresholdG)

        let softThresh = baseSoft / sensitivity
        let mediumThresh = baseMedium / sensitivity
        let hardThresh = baseHard / sensitivity
        let slamCeiling = hardThresh * 1.65

        let tier: VelocityTier
        let multiplier: Double

        if impactG < softThresh {
            tier = .soft
            let progress = clamp01(impactG / max(softThresh, 0.0001))
            multiplier = 0.42 + progress * 0.14 // ~0.42...0.56 (center ~0.49)
        } else if impactG < mediumThresh {
            tier = .medium
            let progress = clamp01((impactG - softThresh) / max(mediumThresh - softThresh, 0.0001))
            multiplier = 0.64 + progress * 0.16 // ~0.64...0.80 (center ~0.72)
        } else if impactG < hardThresh {
            tier = .hard
            let progress = clamp01((impactG - mediumThresh) / max(hardThresh - mediumThresh, 0.0001))
            multiplier = 0.85 + progress * 0.13 // ~0.85...0.98 (center ~0.92)
        } else {
            tier = .slam
            let progress = clamp01((impactG - hardThresh) / max(slamCeiling - hardThresh, 0.0001))
            multiplier = 0.99 + progress * 0.09 // ~0.99...1.08 (center ~1.04)
        }

        return VelocityResult(
            tier: tier,
            volumeMultiplier: multiplier,
            impactG: impactG,
            sourceDescription: String(format: "Accelerometer (%.3fg)", impactG)
        )
    }

    private func recordKeystrokeAndComputeEWMA(
        timestamp: TimeInterval,
        keyGroup: KeyGroup,
        isRepeat: Bool
    ) -> TimeInterval {
        lock.lock()
        defer { lock.unlock() }

        // Exclude modifier keys and held-key repeats from polluting typing cadence EWMA.
        guard keyGroup != .modifier && !isRepeat else {
            return ewmaInterval
        }

        guard let previous = lastKeystrokeTime else {
            lastKeystrokeTime = timestamp
            ewmaInterval = 0.18
            return ewmaInterval
        }

        let deltaT = timestamp - previous
        lastKeystrokeTime = timestamp

        if deltaT > 0.01 && deltaT <= 1.0 {
            ewmaInterval = (0.70 * ewmaInterval) + (0.30 * deltaT)
        } else if deltaT > 1.0 {
            // Returning after a pause resets gently instead of glitching on boot uptime or huge deltas.
            ewmaInterval = 0.20
        }
        return ewmaInterval
    }

    private func estimateFromCadence(
        ewmaInterval: TimeInterval,
        keyGroup: KeyGroup,
        sensitivity: Double
    ) -> VelocityResult {
        let clampedSensitivity = max(0.4, min(2.0, sensitivity.isFinite ? sensitivity : 1.0))

        // Map typing speed (slow ~0.35s -> 0.62, normal ~0.18s -> 0.88, fast ~0.07s -> 1.18).
        let speedRatio = clamp01((0.35 - ewmaInterval) / 0.28)
        let cadenceEnergy = 0.62 + (speedRatio * 0.56)

        let keyMassBias: Double
        switch keyGroup {
        case .space, .enter:
            keyMassBias = 0.18
        case .backspace:
            keyMassBias = 0.08
        case .alpha, .navigation:
            keyMassBias = 0.0
        case .modifier:
            keyMassBias = -0.14
        }

        let jitter = Double.random(in: -0.06...0.06)
        let sensitivityScale = 0.5 + (0.5 * clampedSensitivity)
        let score = (cadenceEnergy + keyMassBias + jitter) * sensitivityScale

        let tier: VelocityTier
        let multiplier: Double

        if score < 0.72 {
            tier = .soft
            let progress = clamp01(score / 0.72)
            multiplier = 0.42 + progress * 0.14
        } else if score < 0.96 {
            tier = .medium
            let progress = clamp01((score - 0.72) / 0.24)
            multiplier = 0.64 + progress * 0.16
        } else if score < 1.18 {
            tier = .hard
            let progress = clamp01((score - 0.96) / 0.22)
            multiplier = 0.85 + progress * 0.13
        } else {
            tier = .slam
            let progress = clamp01((score - 1.18) / 0.25)
            multiplier = 0.99 + progress * 0.09
        }

        return VelocityResult(
            tier: tier,
            volumeMultiplier: multiplier,
            impactG: nil,
            sourceDescription: "Adaptive Cadence"
        )
    }

    private func clamp01(_ value: Double) -> Double {
        guard value.isFinite else { return 0.0 }
        return min(max(value, 0.0), 1.0)
    }
}
