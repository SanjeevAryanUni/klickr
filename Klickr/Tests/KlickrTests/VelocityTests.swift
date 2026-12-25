import XCTest
@testable import KlickrCore

final class VelocityTests: XCTestCase {
    private func makeSettings(
        sensitivity: Double = 1.0,
        softG: Double = 0.012,
        mediumG: Double = 0.028,
        hardG: Double = 0.055
    ) -> SettingsSnapshot {
        SettingsSnapshot(
            isEnabled: true,
            volume: 0.8,
            selectedPackId: "holy-panda",
            velocityMode: .accelerometer,
            sensitivity: sensitivity,
            toneBalance: 0.0,
            releaseEnabled: true,
            releaseVolume: 0.55,
            spatialAudio: true,
            spatialWidth: 0.6,
            reverbMix: 0.0,
            pitchVariation: true,
            playModifierKeys: true,
            playKeyRepeat: false,
            autoMuteOnMic: true,
            hotkeyEnabled: true,
            excludedBundleIds: [],
            softThresholdG: softG,
            mediumThresholdG: mediumG,
            hardThresholdG: hardG,
            launchAtLogin: false
        )
    }

    func testFixedModeAlwaysReturnsMedium() {
        let classifier = VelocityClassifier()
        let settings = makeSettings(sensitivity: 2.0)

        let res1 = classifier.classify(timestamp: 100.0, keyCode: 0, keyGroup: .alpha, mode: .fixed, settings: settings, impactGOverride: 0.9)
        let res2 = classifier.classify(timestamp: 100.05, keyCode: 49, keyGroup: .space, mode: .fixed, settings: settings, impactGOverride: 0.001)

        XCTAssertEqual(res1.tier, .medium)
        XCTAssertEqual(res2.tier, .medium)
        XCTAssertEqual(res1.volumeMultiplier, 0.72, accuracy: 0.001)
        XCTAssertEqual(res1.sourceDescription, "Fixed Medium")
        XCTAssertNil(res1.impactG)
    }

    func testAccelerometerFourTiersAndMultipliers() {
        let classifier = VelocityClassifier()
        let settings = makeSettings(sensitivity: 1.0, softG: 0.012, mediumG: 0.028, hardG: 0.055)

        let soft = classifier.classify(timestamp: 10.0, keyCode: 0, keyGroup: .alpha, mode: .accelerometer, settings: settings, impactGOverride: 0.004)
        let medium = classifier.classify(timestamp: 10.2, keyCode: 0, keyGroup: .alpha, mode: .accelerometer, settings: settings, impactGOverride: 0.020)
        let hard = classifier.classify(timestamp: 10.4, keyCode: 0, keyGroup: .alpha, mode: .accelerometer, settings: settings, impactGOverride: 0.042)
        let slam = classifier.classify(timestamp: 10.6, keyCode: 0, keyGroup: .alpha, mode: .accelerometer, settings: settings, impactGOverride: 0.090)

        XCTAssertEqual(soft.tier, .soft)
        XCTAssertEqual(medium.tier, .medium)
        XCTAssertEqual(hard.tier, .hard)
        XCTAssertEqual(slam.tier, .slam)

        XCTAssertLessThan(soft.volumeMultiplier, medium.volumeMultiplier)
        XCTAssertLessThan(medium.volumeMultiplier, hard.volumeMultiplier)
        XCTAssertLessThan(hard.volumeMultiplier, slam.volumeMultiplier)
        XCTAssertGreaterThan(soft.volumeMultiplier, 0.35)
        XCTAssertLessThanOrEqual(slam.volumeMultiplier, 1.10)
        XCTAssertEqual(hard.sourceDescription, "Accelerometer (0.042g)")
        XCTAssertEqual(hard.impactG ?? -1, 0.042, accuracy: 0.0001)
    }

    func testAccelerometerSensitivityCalibrationAndClamping() {
        let classifier = VelocityClassifier()
        let lowSens = makeSettings(sensitivity: 0.5)
        let highSens = makeSettings(sensitivity: 2.0)
        let extremeLow = makeSettings(sensitivity: 0.01) // clamped to 0.4
        let extremeHigh = makeSettings(sensitivity: 99.0) // clamped to 2.0

        // At 0.020g:
        // default (1.0): soft=0.012, med=0.028 -> medium
        // low (0.5): soft=0.024 -> soft
        // high (2.0): soft=0.006, med=0.014, hard=0.0275 -> hard
        XCTAssertEqual(classifier.classify(timestamp: 1, keyCode: 0, keyGroup: .alpha, mode: .accelerometer, settings: lowSens, impactGOverride: 0.020).tier, .soft)
        XCTAssertEqual(classifier.classify(timestamp: 2, keyCode: 0, keyGroup: .alpha, mode: .accelerometer, settings: highSens, impactGOverride: 0.020).tier, .hard)

        // Clamping verification: extreme values must match 0.4 and 2.0 boundaries without NaN/div0
        let clampedLow = classifier.classify(timestamp: 3, keyCode: 0, keyGroup: .alpha, mode: .accelerometer, settings: extremeLow, impactGOverride: 0.020)
        let exactLow = classifier.classify(timestamp: 4, keyCode: 0, keyGroup: .alpha, mode: .accelerometer, settings: makeSettings(sensitivity: 0.4), impactGOverride: 0.020)
        XCTAssertEqual(clampedLow.tier, exactLow.tier)
        XCTAssertEqual(clampedLow.volumeMultiplier, exactLow.volumeMultiplier, accuracy: 0.0001)

        let clampedHigh = classifier.classify(timestamp: 5, keyCode: 0, keyGroup: .alpha, mode: .accelerometer, settings: extremeHigh, impactGOverride: 0.020)
        let exactHigh = classifier.classify(timestamp: 6, keyCode: 0, keyGroup: .alpha, mode: .accelerometer, settings: highSens, impactGOverride: 0.020)
        XCTAssertEqual(clampedHigh.tier, exactHigh.tier)
        XCTAssertEqual(clampedHigh.volumeMultiplier, exactHigh.volumeMultiplier, accuracy: 0.0001)
    }

    func testAccelerometerHandlesInvertedThresholdsAndNonFiniteOverride() {
        let classifier = VelocityClassifier()
        // Inverted thresholds must still resolve strictly ascending without dead tiers
        let inverted = makeSettings(sensitivity: 1.0, softG: 0.080, mediumG: 0.020, hardG: 0.010)

        let soft = classifier.classify(timestamp: 1, keyCode: 0, keyGroup: .alpha, mode: .accelerometer, settings: inverted, impactGOverride: 0.010)
        let slam = classifier.classify(timestamp: 2, keyCode: 0, keyGroup: .alpha, mode: .accelerometer, settings: inverted, impactGOverride: 0.200)
        let nanResult = classifier.classify(timestamp: 3, keyCode: 0, keyGroup: .alpha, mode: .accelerometer, settings: makeSettings(), impactGOverride: .nan)

        XCTAssertEqual(soft.tier, .soft)
        XCTAssertEqual(slam.tier, .slam)
        XCTAssertEqual(nanResult.tier, .soft)
        XCTAssertTrue(nanResult.volumeMultiplier.isFinite)
    }

    func testAdaptiveCadenceBootUptimeFirstPressAndKeyMass() {
        let classifier = VelocityClassifier()
        classifier.resetCadenceState()
        let settings = makeSettings(sensitivity: 1.0)

        // First press at a huge boot uptime must initialize cleanly to normal cadence.
        let first = classifier.classify(timestamp: 185_432.5, keyCode: 0, keyGroup: .alpha, mode: .cadence, settings: settings)
        XCTAssertEqual(first.sourceDescription, "Adaptive Cadence")
        XCTAssertNil(first.impactG)
        XCTAssertTrue(first.volumeMultiplier.isFinite)
        XCTAssertGreaterThan(first.volumeMultiplier, 0.4)

        // Rapid burst raises velocity relative to slow typing.
        var ts = 185_433.0
        var lastFast = first
        for _ in 0..<12 {
            ts += 0.065
            lastFast = classifier.classify(timestamp: ts, keyCode: 0, keyGroup: .alpha, mode: .cadence, settings: settings)
        }

        classifier.resetCadenceState()
        ts = 200_000.0
        var lastSlow = first
        for _ in 0..<8 {
            ts += 0.36
            lastSlow = classifier.classify(timestamp: ts, keyCode: 0, keyGroup: .alpha, mode: .cadence, settings: settings)
        }

        XCTAssertGreaterThan(lastFast.volumeMultiplier, lastSlow.volumeMultiplier)

        // Key-mass weighting: space/enter heavier than modifier at identical cadence.
        classifier.resetCadenceState()
        _ = classifier.classify(timestamp: 500.0, keyCode: 0, keyGroup: .alpha, mode: .cadence, settings: settings)
        let modRes = classifier.classify(timestamp: 500.18, keyCode: 56, keyGroup: .modifier, mode: .cadence, settings: settings)
        classifier.resetCadenceState()
        _ = classifier.classify(timestamp: 500.0, keyCode: 0, keyGroup: .alpha, mode: .cadence, settings: settings)
        let spaceRes = classifier.classify(timestamp: 500.18, keyCode: 49, keyGroup: .space, mode: .cadence, settings: settings)
        XCTAssertGreaterThan(spaceRes.volumeMultiplier, modRes.volumeMultiplier)

        // Huge idle pause (>1s) resets gently instead of crashing or sticking fast.
        let afterPause = classifier.classify(timestamp: 900.0, keyCode: 0, keyGroup: .alpha, mode: .cadence, settings: settings)
        XCTAssertTrue(afterPause.volumeMultiplier.isFinite)
    }

    func testRingBufferWrapAroundOrderAndReset() {
        var buffer = RingBuffer<Int>(capacity: 4)
        XCTAssertTrue(buffer.isEmpty)
        XCTAssertNil(buffer.newest)

        buffer.append(1)
        buffer.append(2)
        buffer.append(3)
        XCTAssertEqual(buffer.count, 3)
        XCTAssertEqual(buffer.toArray(), [1, 2, 3])
        XCTAssertEqual(buffer.newest, 3)

        buffer.append(4)
        buffer.append(5)
        buffer.append(6)
        XCTAssertEqual(buffer.count, 4)
        XCTAssertEqual(buffer.toArray(), [3, 4, 5, 6])
        XCTAssertEqual(buffer.newest, 6)

        // Filter peak inside a lookback/lookahead window using forEach (mirrors getPeakImpact).
        var sampleBuf = RingBuffer<AccelerationSample>(capacity: 5)
        let samples = [
            AccelerationSample(timestamp: 10.000, x: 0, y: 0, z: 1, deltaMagnitude: 0.01),
            AccelerationSample(timestamp: 10.015, x: 0, y: 0, z: 1, deltaMagnitude: 0.08),
            AccelerationSample(timestamp: 10.030, x: 0, y: 0, z: 1, deltaMagnitude: 0.03),
            AccelerationSample(timestamp: 10.045, x: 0, y: 0, z: 1, deltaMagnitude: 0.02),
            AccelerationSample(timestamp: 10.060, x: 0, y: 0, z: 1, deltaMagnitude: 0.25),
            AccelerationSample(timestamp: 10.090, x: 0, y: 0, z: 1, deltaMagnitude: 0.50)
        ]
        samples.forEach { sampleBuf.append($0) }
        XCTAssertEqual(sampleBuf.count, 5) // first sample overwritten

        let targetTs = 10.035
        let lower = targetTs - 0.025 // 10.010
        let upper = targetTs + 0.005 // 10.040
        var peak = 0.0
        sampleBuf.forEach { s in
            if s.timestamp >= lower && s.timestamp <= upper {
                peak = max(peak, s.deltaMagnitude)
            }
        }
        XCTAssertEqual(peak, 0.08, accuracy: 0.0001)

        buffer.removeAll()
        XCTAssertTrue(buffer.isEmpty)
        XCTAssertEqual(buffer.count, 0)
        XCTAssertNil(buffer.newest)
    }

    func testGravityBaselineTrackerTiltSafeWarmup() {
        var tracker = GravityBaselineTracker()
        // Tilted device resting at (0.3, -0.4, 0.866)
        for _ in 0..<GravityBaselineTracker.warmupSampleCount {
            let delta = tracker.update(x: 0.3, y: -0.4, z: 0.866)
            XCTAssertEqual(delta, 0.0, accuracy: 0.0001)
        }

        // Steady tilted reading after warm-up has ~0 delta
        let steady = tracker.update(x: 0.3, y: -0.4, z: 0.866)
        XCTAssertEqual(steady, 0.0, accuracy: 0.001)

        // Sudden 0.05g vertical tap reports ~0.05g
        let tap = tracker.update(x: 0.3, y: -0.4, z: 0.916)
        XCTAssertEqual(tap, 0.05, accuracy: 0.005)

        tracker.reset()
        XCTAssertEqual(tracker.update(x: 0.0, y: 1.0, z: 0.0), 0.0)
    }

    func testParseSPUReportValidation() {
        // Valid 18-byte report with x=0.25g, y=-0.5g, z=1.0g
        var valid = [UInt8](repeating: 0, count: 18)
        writeInt32LE(Int32(0.25 * 65536.0), into: &valid, offset: 6)
        writeInt32LE(Int32(-0.5 * 65536.0), into: &valid, offset: 10)
        writeInt32LE(Int32(1.0 * 65536.0), into: &valid, offset: 14)

        let parsed = valid.withUnsafeBufferPointer {
            AccelerometerReader.parseSPUReport($0.baseAddress!, length: $0.count)
        }
        XCTAssertNotNil(parsed)
        XCTAssertEqual(parsed?.x ?? 99, 0.25, accuracy: 0.0001)
        XCTAssertEqual(parsed?.y ?? 99, -0.5, accuracy: 0.0001)
        XCTAssertEqual(parsed?.z ?? 99, 1.0, accuracy: 0.0001)

        // Truncated report rejected
        let truncated = valid.withUnsafeBufferPointer {
            AccelerometerReader.parseSPUReport($0.baseAddress!, length: 17)
        }
        XCTAssertNil(truncated)

        // Corrupt spike (>20g) rejected
        var spike = valid
        writeInt32LE(Int32(25.0 * 65536.0), into: &spike, offset: 6)
        let rejected = spike.withUnsafeBufferPointer {
            AccelerometerReader.parseSPUReport($0.baseAddress!, length: $0.count)
        }
        XCTAssertNil(rejected)
    }

    private func writeInt32LE(_ value: Int32, into bytes: inout [UInt8], offset: Int) {
        let u = UInt32(bitPattern: value)
        bytes[offset] = UInt8(u & 0xFF)
        bytes[offset + 1] = UInt8((u >> 8) & 0xFF)
        bytes[offset + 2] = UInt8((u >> 16) & 0xFF)
        bytes[offset + 3] = UInt8((u >> 24) & 0xFF)
    }
}
