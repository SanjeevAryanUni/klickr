import XCTest
import Foundation
@testable import KlickrCore

final class SoundEngineTests: XCTestCase {
    func testAppSettingsClampingSnapshotAndResetCalibration() {
        let suiteName = "com.klickr.tests.\(UUID().uuidString)"
        guard let defaults = UserDefaults(suiteName: suiteName) else {
            XCTFail("Failed to create isolated UserDefaults suite")
            return
        }
        defer { defaults.removePersistentDomain(forName: suiteName) }

        let settings = AppSettings(userDefaults: defaults, managesSystemService: false)

        // Verify defaults
        XCTAssertTrue(settings.isEnabled)
        XCTAssertEqual(settings.volume, AppSettings.defaultVolume, accuracy: 0.0001)
        XCTAssertEqual(settings.sensitivity, AppSettings.defaultSensitivity, accuracy: 0.0001)
        XCTAssertEqual(settings.softThresholdG, AppSettings.defaultSoftThresholdG, accuracy: 0.0001)

        // Clamping bounds + non-finite fallback
        settings.volume = 5.0
        XCTAssertEqual(settings.volume, 1.0, accuracy: 0.0001)
        settings.volume = -2.0
        XCTAssertEqual(settings.volume, 0.0, accuracy: 0.0001)
        settings.volume = .nan
        XCTAssertEqual(settings.volume, AppSettings.defaultVolume, accuracy: 0.0001)

        settings.sensitivity = 0.05
        XCTAssertEqual(settings.sensitivity, 0.4, accuracy: 0.0001)
        settings.sensitivity = 9.0
        XCTAssertEqual(settings.sensitivity, 2.0, accuracy: 0.0001)

        settings.toneBalance = -5.0
        XCTAssertEqual(settings.toneBalance, -1.0, accuracy: 0.0001)
        settings.toneBalance = 5.0
        XCTAssertEqual(settings.toneBalance, 1.0, accuracy: 0.0001)

        settings.reverbMix = 0.9
        XCTAssertEqual(settings.reverbMix, 0.25, accuracy: 0.0001)

        settings.selectedPackId = "   "
        XCTAssertEqual(settings.selectedPackId, AppSettings.defaultPackId)

        settings.toggleExclusion(bundleId: "com.apple.Terminal")
        settings.toggleExclusion(bundleId: "us.zoom.xos")
        XCTAssertEqual(settings.excludedBundleIds, ["com.apple.Terminal", "us.zoom.xos"])
        settings.toggleExclusion(bundleId: "com.apple.Terminal")
        XCTAssertEqual(settings.excludedBundleIds, ["us.zoom.xos"])

        // Snapshot round-trip
        settings.velocityMode = .cadence
        settings.pitchVariation = false
        settings.softThresholdG = 0.025
        settings.mediumThresholdG = 0.060
        settings.hardThresholdG = 0.120

        let snap = settings.snapshot()
        XCTAssertEqual(snap.velocityMode, .cadence)
        XCTAssertFalse(snap.pitchVariation)
        XCTAssertEqual(snap.softThresholdG, 0.025, accuracy: 0.0001)
        XCTAssertEqual(snap.mediumThresholdG, 0.060, accuracy: 0.0001)
        XCTAssertEqual(snap.hardThresholdG, 0.120, accuracy: 0.0001)
        XCTAssertEqual(snap.excludedBundleIds, ["us.zoom.xos"])

        // Reset calibration restores defaults without clearing exclusions or velocity mode
        settings.resetCalibration()
        XCTAssertEqual(settings.sensitivity, AppSettings.defaultSensitivity, accuracy: 0.0001)
        XCTAssertEqual(settings.softThresholdG, AppSettings.defaultSoftThresholdG, accuracy: 0.0001)
        XCTAssertEqual(settings.mediumThresholdG, AppSettings.defaultMediumThresholdG, accuracy: 0.0001)
        XCTAssertEqual(settings.hardThresholdG, AppSettings.defaultHardThresholdG, accuracy: 0.0001)
        XCTAssertEqual(settings.velocityMode, .cadence)
        XCTAssertEqual(settings.excludedBundleIds, ["us.zoom.xos"])

        // Persistence round-trip into a fresh instance
        let reloaded = AppSettings(userDefaults: defaults, managesSystemService: false)
        XCTAssertEqual(reloaded.snapshot(), settings.snapshot())
        XCTAssertNil(reloaded.lastLaunchAtLoginError)

        // Reset all defaults restores factory settings cleanly
        reloaded.isEnabled = false
        reloaded.volume = 0.25
        reloaded.selectedPackId = "custom-pack"
        reloaded.velocityMode = .fixed
        reloaded.toneBalance = 0.8
        reloaded.releaseEnabled = false
        reloaded.releaseVolume = 0.1
        reloaded.spatialAudio = false
        reloaded.spatialWidth = 0.1
        reloaded.reverbMix = 0.2
        reloaded.pitchVariation = false
        reloaded.playModifierKeys = false
        reloaded.playKeyRepeat = true
        reloaded.autoMuteOnMic = false
        reloaded.hotkeyEnabled = false
        reloaded.hotkeyKeyCode = 40
        reloaded.hotkeyModifiers = 2048 // optionKey
        reloaded.toggleExclusion(bundleId: "com.example.App")

        reloaded.resetAllDefaults()
        XCTAssertTrue(reloaded.isEnabled)
        XCTAssertEqual(reloaded.volume, AppSettings.defaultVolume, accuracy: 0.0001)
        XCTAssertEqual(reloaded.selectedPackId, AppSettings.defaultPackId)
        XCTAssertEqual(reloaded.velocityMode, .accelerometer)
        XCTAssertEqual(reloaded.toneBalance, AppSettings.defaultToneBalance, accuracy: 0.0001)
        XCTAssertTrue(reloaded.releaseEnabled)
        XCTAssertEqual(reloaded.releaseVolume, AppSettings.defaultReleaseVolume, accuracy: 0.0001)
        XCTAssertTrue(reloaded.spatialAudio)
        XCTAssertEqual(reloaded.spatialWidth, AppSettings.defaultSpatialWidth, accuracy: 0.0001)
        XCTAssertEqual(reloaded.reverbMix, AppSettings.defaultReverbMix, accuracy: 0.0001)
        XCTAssertTrue(reloaded.pitchVariation)
        XCTAssertTrue(reloaded.playModifierKeys)
        XCTAssertFalse(reloaded.playKeyRepeat)
        XCTAssertTrue(reloaded.autoMuteOnMic)
        XCTAssertTrue(reloaded.hotkeyEnabled)
        XCTAssertEqual(reloaded.hotkeyKeyCode, AppSettings.defaultHotkeyKeyCode)
        XCTAssertEqual(reloaded.hotkeyModifiers, AppSettings.defaultHotkeyModifiers)
        XCTAssertTrue(reloaded.excludedBundleIds.isEmpty)

        // Stale Launch at Login errors clear on .enabled and .notRegistered
        XCTAssertNil(AppSettings.nextLaunchAtLoginError(
            current: AppSettings.launchAtLoginApprovalMessage,
            isEnabled: false,
            isNotRegistered: true,
            requiresApproval: false
        ))
        XCTAssertNil(AppSettings.nextLaunchAtLoginError(
            current: "Old error",
            isEnabled: true,
            isNotRegistered: false,
            requiresApproval: false
        ))
        XCTAssertEqual(
            AppSettings.nextLaunchAtLoginError(
                current: nil,
                isEnabled: false,
                isNotRegistered: false,
                requiresApproval: true
            ),
            AppSettings.launchAtLoginApprovalMessage
        )
        XCTAssertEqual(
            AppSettings.nextLaunchAtLoginError(
                current: "Transient error",
                isEnabled: false,
                isNotRegistered: false,
                requiresApproval: false
            ),
            "Transient error"
        )
    }

    func testSoundPackLoaderSkipsOversizedManifest() throws {
        let fm = FileManager.default
        let tmpDir = fm.temporaryDirectory.appendingPathComponent("klickr-big-manifest-\(UUID().uuidString)")
        let packDir = tmpDir.appendingPathComponent("oversized")
        try fm.createDirectory(at: packDir, withIntermediateDirectories: true)
        defer { try? fm.removeItem(at: tmpDir) }

        let oversizedData = Data(repeating: 0x20, count: Int(SoundPackLoader.maxManifestBytes) + 1)
        try oversizedData.write(to: packDir.appendingPathComponent("manifest.json"))

        let loaded = SoundPackLoader.shared.loadPacks(from: tmpDir, isCustom: true)
        XCTAssertTrue(loaded.isEmpty)
    }

    func testSoundEngineMuteMissingBufferAndPreviewIsolation() throws {
        let packs = SoundPackLoader.shared.loadBuiltInPacks()
        guard packs.count >= 2 else {
            throw XCTSkip("Need at least 2 built-in packs to test preview isolation")
        }

        let primary = packs[0]
        let secondary = packs[1]
        let engine = SoundEngine.shared
        engine.loadPack(primary)

        let deadline = Date().addingTimeInterval(2.0)
        while engine.loadedPackId != primary.id && Date() < deadline {
            RunLoop.current.run(until: Date().addingTimeInterval(0.02))
        }
        XCTAssertEqual(engine.loadedPackId, primary.id)

        // True 0% mute returns safely with no crash or side effects.
        let silentSettings = SettingsSnapshot(
            isEnabled: true,
            volume: 0.0,
            selectedPackId: primary.id,
            velocityMode: .fixed,
            sensitivity: 1.0,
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
            softThresholdG: 0.012,
            mediumThresholdG: 0.028,
            hardThresholdG: 0.055,
            launchAtLogin: false
        )
        engine.play(group: .alpha, phase: .press, tier: .slam, keyCode: 0, volumeMultiplier: 1.0, settings: silentSettings)

        // Previewing another pack must NEVER overwrite loadedPackId.
        engine.preview(pack: secondary)
        RunLoop.current.run(until: Date().addingTimeInterval(0.15))
        XCTAssertEqual(engine.loadedPackId, primary.id)

        // Missing / corrupt WAV files in a custom pack must not crash SoundEngine.
        let tmpDir = FileManager.default.temporaryDirectory
            .appendingPathComponent("klickr-corrupt-pack-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: tmpDir, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: tmpDir) }
        try Data("not a wav".utf8).write(to: tmpDir.appendingPathComponent("bad.wav"))

        let brokenPack = SoundPack(
            schemaVersion: 2,
            id: "broken-test-pack",
            name: "Broken Test",
            type: "Linear",
            description: "Resilience test",
            author: "Test",
            license: "MIT",
            keyGroups: ["alpha"],
            sounds: SoundPackManifestSounds(
                press: ["alpha": ["missing.wav", "bad.wav"]],
                release: nil
            ),
            directoryURL: tmpDir,
            isCustom: true
        )
        engine.loadPack(brokenPack)
        RunLoop.current.run(until: Date().addingTimeInterval(0.25))
        // Empty/corrupt pack must preserve the previous working loadedPackId.
        XCTAssertEqual(engine.loadedPackId, primary.id)
        engine.play(group: .alpha, phase: .press, tier: .medium, keyCode: 0, volumeMultiplier: 0.72, settings: silentSettings)
        engine.play(group: .alpha, phase: .release, tier: .medium, keyCode: 0, volumeMultiplier: 0.72, settings: silentSettings)

        // Restore a valid pack cleanly.
        engine.loadPack(primary)
    }

    func testPackLibraryCustomImportValidationAndCleanup() throws {
        let library = PackLibrary.shared
        library.reload()
        let fm = FileManager.default
        let tempRoot = fm.temporaryDirectory.appendingPathComponent("klickr-import-tests-\(UUID().uuidString)")
        try fm.createDirectory(at: tempRoot, withIntermediateDirectories: true)
        defer { try? fm.removeItem(at: tempRoot) }

        // 1. Invalid JSON rejected
        let badJsonDir = tempRoot.appendingPathComponent("bad-json")
        try fm.createDirectory(at: badJsonDir, withIntermediateDirectories: true)
        try Data("{not valid json".utf8).write(to: badJsonDir.appendingPathComponent("manifest.json"))
        XCTAssertThrowsError(try library.importCustomPack(from: badJsonDir)) { error in
            guard case PackLibraryError.invalidManifest = error else {
                XCTFail("Expected invalidManifest, got \(error)")
                return
            }
        }

        // 2. Traversal path in manifest rejected
        let traversalDir = tempRoot.appendingPathComponent("traversal")
        try fm.createDirectory(at: traversalDir, withIntermediateDirectories: true)
        let traversalManifest = """
        {
          "schemaVersion": 2,
          "id": "traversal-test-\(Int.random(in: 1000...9999))",
          "name": "Traversal Test",
          "type": "Linear",
          "description": "Should fail",
          "author": "Test",
          "keyGroups": ["alpha"],
          "sounds": { "press": { "alpha": ["../escape.wav"] } }
        }
        """
        try Data(traversalManifest.utf8).write(to: traversalDir.appendingPathComponent("manifest.json"))
        XCTAssertThrowsError(try library.importCustomPack(from: traversalDir))

        // 3. Invalid pack ID rejected
        let badIdDir = tempRoot.appendingPathComponent("bad-id")
        try fm.createDirectory(at: badIdDir, withIntermediateDirectories: true)
        let badIdManifest = """
        {
          "schemaVersion": 2,
          "id": "../evil",
          "name": "Bad ID",
          "type": "Linear",
          "description": "Should fail",
          "author": "Test",
          "keyGroups": ["alpha"],
          "sounds": { "press": { "alpha": ["press/a.wav"] } }
        }
        """
        try Data(badIdManifest.utf8).write(to: badIdDir.appendingPathComponent("manifest.json"))
        XCTAssertThrowsError(try library.importCustomPack(from: badIdDir)) { error in
            guard case PackLibraryError.invalidPackID = error else {
                XCTFail("Expected invalidPackID, got \(error)")
                return
            }
        }

        // 4. Too many files rejected (> 200)
        let manyFilesDir = tempRoot.appendingPathComponent("too-many")
        try fm.createDirectory(at: manyFilesDir, withIntermediateDirectories: true)
        for i in 0...PackLibrary.maxImportFileCount {
            try Data([0]).write(to: manyFilesDir.appendingPathComponent("f\(i).txt"))
        }
        XCTAssertThrowsError(try library.importCustomPack(from: manyFilesDir)) { error in
            guard case PackLibraryError.tooManyFiles = error else {
                XCTFail("Expected tooManyFiles, got \(error)")
                return
            }
        }

        // 4b. Empty-directory DoS rejected (> 200 subdirectories)
        let manyDirsRoot = tempRoot.appendingPathComponent("too-many-dirs")
        try fm.createDirectory(at: manyDirsRoot, withIntermediateDirectories: true)
        for i in 0...PackLibrary.maxImportFileCount {
            try fm.createDirectory(at: manyDirsRoot.appendingPathComponent("d\(i)"), withIntermediateDirectories: true)
        }
        XCTAssertThrowsError(try library.importCustomPack(from: manyDirsRoot)) { error in
            guard case PackLibraryError.tooManyFiles = error else {
                XCTFail("Expected tooManyFiles for empty directories, got \(error)")
                return
            }
        }

        // 4c. Unsupported schemaVersion rejected (1 and 3)
        for unsupportedVersion in [1, 3] {
            let badSchemaDir = tempRoot.appendingPathComponent("bad-schema-\(unsupportedVersion)")
            try fm.createDirectory(at: badSchemaDir, withIntermediateDirectories: true)
            let manifest = """
            {
              "schemaVersion": \(unsupportedVersion),
              "id": "schema-test-\(unsupportedVersion)",
              "name": "Bad Schema",
              "type": "Linear",
              "description": "Should fail",
              "author": "Test",
              "keyGroups": ["alpha"],
              "sounds": { "press": { "alpha": ["press/a.wav"] } }
            }
            """
            try Data(manifest.utf8).write(to: badSchemaDir.appendingPathComponent("manifest.json"))
            XCTAssertThrowsError(try library.importCustomPack(from: badSchemaDir)) { error in
                guard case PackLibraryError.unsupportedSchemaVersion(let v) = error, v == unsupportedVersion else {
                    XCTFail("Expected unsupportedSchemaVersion(\(unsupportedVersion)), got \(error)")
                    return
                }
            }
        }

        // 4d. Bare "." path rejected by SoundPack
        XCTAssertFalse(SoundPack.isSafeRelativePath("."))

        // 5. Valid minimal custom pack imports, blocks duplicate ID, and removes cleanly
        let uniqueId = "klickr-unit-\(UUID().uuidString.prefix(8).lowercased())"
        let validDir = tempRoot.appendingPathComponent("valid-pack")
        let pressDir = validDir.appendingPathComponent("press")
        try fm.createDirectory(at: pressDir, withIntermediateDirectories: true)
        try writeTinyWAV(to: pressDir.appendingPathComponent("alpha_1.wav"))

        let validManifest = """
        {
          "schemaVersion": 2,
          "id": "\(uniqueId)",
          "name": "Unit Test Pack",
          "type": "Linear",
          "description": "Minimal valid pack for XCTest",
          "author": "Klickr Tests",
          "license": "MIT",
          "keyGroups": ["alpha"],
          "sounds": { "press": { "alpha": ["press/alpha_1.wav"] } }
        }
        """
        try Data(validManifest.utf8).write(to: validDir.appendingPathComponent("manifest.json"))

        defer { try? library.removeCustomPack(id: uniqueId) }
        let imported = try library.importCustomPack(from: validDir)
        XCTAssertEqual(imported.id, uniqueId)
        XCTAssertTrue(imported.isCustom)
        XCTAssertNotNil(library.pack(withId: uniqueId))

        // Duplicate import rejected
        XCTAssertThrowsError(try library.importCustomPack(from: validDir)) { error in
            guard case PackLibraryError.duplicatePackID = error else {
                XCTFail("Expected duplicatePackID, got \(error)")
                return
            }
        }

        try library.removeCustomPack(id: uniqueId)
        XCTAssertNil(library.pack(withId: uniqueId))
    }

    private func writeTinyWAV(to url: URL) throws {
        let sampleRate: UInt32 = 44_100
        let channels: UInt16 = 2
        let bitsPerSample: UInt16 = 16
        let frameCount = 441 // 10 ms
        let dataSize = UInt32(frameCount * Int(channels) * Int(bitsPerSample / 8))
        let byteRate = sampleRate * UInt32(channels) * UInt32(bitsPerSample / 8)
        let blockAlign = channels * (bitsPerSample / 8)

        var data = Data()
        data.append(contentsOf: "RIFF".utf8)
        appendUInt32LE(36 + dataSize, to: &data)
        data.append(contentsOf: "WAVE".utf8)
        data.append(contentsOf: "fmt ".utf8)
        appendUInt32LE(16, to: &data)
        appendUInt16LE(1, to: &data) // PCM
        appendUInt16LE(channels, to: &data)
        appendUInt32LE(sampleRate, to: &data)
        appendUInt32LE(byteRate, to: &data)
        appendUInt16LE(blockAlign, to: &data)
        appendUInt16LE(bitsPerSample, to: &data)
        data.append(contentsOf: "data".utf8)
        appendUInt32LE(dataSize, to: &data)

        for i in 0..<frameCount {
            let env = 1.0 - (Double(i) / Double(frameCount))
            let sample = Int16(sin(Double(i) * 0.15) * 12_000.0 * env)
            appendUInt16LE(UInt16(bitPattern: sample), to: &data)
            appendUInt16LE(UInt16(bitPattern: sample), to: &data)
        }

        try data.write(to: url)
    }

    private func appendUInt16LE(_ v: UInt16, to data: inout Data) {
        data.append(UInt8(v & 0xFF))
        data.append(UInt8((v >> 8) & 0xFF))
    }

    private func appendUInt32LE(_ v: UInt32, to data: inout Data) {
        data.append(UInt8(v & 0xFF))
        data.append(UInt8((v >> 8) & 0xFF))
        data.append(UInt8((v >> 16) & 0xFF))
        data.append(UInt8((v >> 24) & 0xFF))
    }
}
