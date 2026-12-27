import XCTest
import AppKit
import Carbon
import Foundation
@testable import KlickrCore

final class V220Tests: XCTestCase {
    // MARK: - Hotkey Defaults, Formatting, Persistence & Recorder Policy

    func testHotkeyDefaultsDisplayStringAndSanitization() {
        let suiteName = "com.klickr.tests.hotkey.\(UUID().uuidString)"
        guard let defaults = UserDefaults(suiteName: suiteName) else {
            XCTFail("Failed to create isolated UserDefaults suite")
            return
        }
        defer { defaults.removePersistentDomain(forName: suiteName) }

        let settings = AppSettings(userDefaults: defaults, managesSystemService: false)
        XCTAssertEqual(settings.hotkeyKeyCode, UInt32(kVK_ANSI_M))
        XCTAssertEqual(settings.hotkeyKeyCode, 46)
        XCTAssertEqual(settings.hotkeyModifiers, UInt32(cmdKey | shiftKey))
        XCTAssertEqual(settings.hotkeyDisplayString, "⌘⇧M")
        XCTAssertTrue(settings.isDefaultHotkey)

        // Formatting examples
        XCTAssertEqual(
            AppSettings.hotkeyDisplayString(keyCode: UInt32(kVK_ANSI_K), modifiers: UInt32(controlKey | optionKey)),
            "⌃⌥K"
        )
        XCTAssertEqual(
            AppSettings.hotkeyDisplayString(
                keyCode: UInt32(kVK_Space),
                modifiers: UInt32(controlKey | optionKey | cmdKey | shiftKey)
            ),
            "⌃⌥⌘⇧Space"
        )
        XCTAssertEqual(
            AppSettings.hotkeyDisplayString(keyCode: UInt32(kVK_F12), modifiers: UInt32(optionKey)),
            "⌥F12"
        )
        XCTAssertEqual(AppSettings.menuKeyEquivalent(for: UInt32(kVK_ANSI_K)), "k")
        XCTAssertEqual(AppSettings.menuKeyEquivalent(for: UInt32(kVK_Space)), " ")

        // KeyCode 0 (kVK_ANSI_A) must persist cleanly across reload instead of falling back to 46.
        settings.hotkeyKeyCode = UInt32(kVK_ANSI_A) // 0
        settings.hotkeyModifiers = UInt32(controlKey | optionKey)
        XCTAssertEqual(settings.hotkeyDisplayString, "⌃⌥A")
        XCTAssertFalse(settings.isDefaultHotkey)

        let reloaded = AppSettings(userDefaults: defaults, managesSystemService: false)
        XCTAssertEqual(reloaded.hotkeyKeyCode, UInt32(kVK_ANSI_A))
        XCTAssertEqual(reloaded.hotkeyModifiers, UInt32(controlKey | optionKey))
        XCTAssertEqual(reloaded.hotkeyDisplayString, "⌃⌥A")

        // Invalid modifiers (missing cmd/ctrl/opt) and modifier-only keyCodes sanitize back to safe defaults.
        reloaded.hotkeyModifiers = UInt32(shiftKey)
        XCTAssertEqual(reloaded.hotkeyModifiers, AppSettings.defaultHotkeyModifiers)
        reloaded.hotkeyModifiers = 0
        XCTAssertEqual(reloaded.hotkeyModifiers, AppSettings.defaultHotkeyModifiers)
        reloaded.hotkeyKeyCode = 55 // Left Command
        XCTAssertEqual(reloaded.hotkeyKeyCode, AppSettings.defaultHotkeyKeyCode)
        reloaded.hotkeyKeyCode = 250
        XCTAssertEqual(reloaded.hotkeyKeyCode, AppSettings.defaultHotkeyKeyCode)

        // Reset restores ⌘⇧M
        reloaded.hotkeyKeyCode = UInt32(kVK_ANSI_K)
        reloaded.hotkeyModifiers = UInt32(controlKey | optionKey)
        reloaded.resetHotkey()
        XCTAssertTrue(reloaded.isDefaultHotkey)
        XCTAssertEqual(reloaded.hotkeyDisplayString, "⌘⇧M")
    }

    @MainActor
    func testShortcutRecorderKeyEvaluationPolicy() {
        // Esc cancels cleanly
        XCTAssertEqual(
            RulesSettingsView.evaluateShortcutKeyEvent(keyCode: 53, modifierFlags: []),
            .cancel
        )
        // Modifier-only keys ignored
        for modCode: UInt16 in [54, 55, 56, 57, 58, 59, 60, 61, 62, 63] {
            XCTAssertEqual(
                RulesSettingsView.evaluateShortcutKeyEvent(keyCode: modCode, modifierFlags: [.command]),
                .ignoreModifierOnly
            )
        }
        // Unmodified or Shift-only rejected
        XCTAssertEqual(
            RulesSettingsView.evaluateShortcutKeyEvent(keyCode: UInt16(kVK_ANSI_M), modifierFlags: []),
            .rejectMissingModifier
        )
        XCTAssertEqual(
            RulesSettingsView.evaluateShortcutKeyEvent(keyCode: UInt16(kVK_ANSI_M), modifierFlags: [.shift]),
            .rejectMissingModifier
        )
        // Valid combinations accepted with Carbon modifier mask
        XCTAssertEqual(
            RulesSettingsView.evaluateShortcutKeyEvent(keyCode: UInt16(kVK_ANSI_K), modifierFlags: [.control, .option]),
            .accept(keyCode: UInt32(kVK_ANSI_K), modifiers: UInt32(controlKey | optionKey))
        )
        XCTAssertEqual(
            RulesSettingsView.evaluateShortcutKeyEvent(keyCode: UInt16(kVK_ANSI_M), modifierFlags: [.command, .shift]),
            .accept(keyCode: UInt32(kVK_ANSI_M), modifiers: UInt32(cmdKey | shiftKey))
        )
    }

    // MARK: - GlobalHotkey Dynamic Registration Inputs

    func testGlobalHotkeyInputValidationAndDynamicRegistration() {
        XCTAssertNil(GlobalHotkey.validateInputs(keyCode: UInt32(kVK_ANSI_M), modifiers: UInt32(cmdKey | shiftKey)))
        XCTAssertNil(GlobalHotkey.validateInputs(keyCode: UInt32(kVK_ANSI_A), modifiers: UInt32(controlKey)))
        XCTAssertEqual(
            GlobalHotkey.validateInputs(keyCode: UInt32(kVK_ANSI_M), modifiers: 0),
            .missingModifier
        )
        XCTAssertEqual(
            GlobalHotkey.validateInputs(keyCode: UInt32(kVK_ANSI_M), modifiers: UInt32(shiftKey)),
            .missingModifier
        )
        XCTAssertEqual(
            GlobalHotkey.validateInputs(keyCode: 55, modifiers: UInt32(cmdKey)),
            .modifierOnlyKeyCode
        )
        XCTAssertEqual(
            GlobalHotkey.validateInputs(keyCode: 200, modifiers: UInt32(cmdKey)),
            .invalidKeyCode(200)
        )

        let hotkey = GlobalHotkey.shared
        defer {
            hotkey.unregister()
            RunLoop.current.run(until: Date().addingTimeInterval(0.05))
        }

        // Invalid input surfaces registrationError and never registers a hotKeyRef
        hotkey.register(keyCode: UInt32(kVK_ANSI_M), modifiers: UInt32(shiftKey), enabled: true) {}
        RunLoop.current.run(until: Date().addingTimeInterval(0.05))
        XCTAssertFalse(hotkey.isRegistered)
        XCTAssertNotNil(hotkey.registrationError)

        // Valid dynamic registration updates desiredShortcut and registers cleanly (unless OS hotkey collides)
        let customCode = UInt32(kVK_F19)
        let customMods = UInt32(controlKey | optionKey | shiftKey)
        hotkey.register(keyCode: customCode, modifiers: customMods, enabled: true) {}
        RunLoop.current.run(until: Date().addingTimeInterval(0.05))
        XCTAssertEqual(hotkey.desiredShortcut.keyCode, customCode)
        XCTAssertEqual(hotkey.desiredShortcut.modifiers, customMods)
        if hotkey.registrationError == nil {
            XCTAssertTrue(hotkey.isRegistered)
            XCTAssertEqual(hotkey.activeShortcut?.keyCode, customCode)
            XCTAssertEqual(hotkey.activeShortcut?.modifiers, customMods)
        }

        // Unregister clears registration cleanly
        hotkey.unregister()
        RunLoop.current.run(until: Date().addingTimeInterval(0.05))
        XCTAssertFalse(hotkey.isRegistered)
        XCTAssertNil(hotkey.activeShortcut)
        XCTAssertNil(hotkey.registrationError)
    }

    // MARK: - PackLibrary .importing-* Cleanup, Undo Rollback & WAV Caps

    func testPackLibraryCleansOrphanedImportingDirsPreservingValidPacks() throws {
        let fm = FileManager.default
        let root = fm.temporaryDirectory.appendingPathComponent("klickr-cleanup-\(UUID().uuidString)")
        let customDir = root.appendingPathComponent("CustomPacks")
        let rollbackDir = root.appendingPathComponent("Rollback")
        try fm.createDirectory(at: customDir, withIntermediateDirectories: true)
        try fm.createDirectory(at: rollbackDir, withIntermediateDirectories: true)
        defer { try? fm.removeItem(at: root) }

        // Create valid custom pack folder
        let validPackDir = customDir.appendingPathComponent("valid-custom")
        try createMinimalPackFolder(at: validPackDir, id: "valid-custom", name: "Valid Custom")

        // Create orphaned .importing-* staging folders with leftover contents
        let orphan1 = customDir.appendingPathComponent(".importing-\(UUID().uuidString)")
        let orphan2 = customDir.appendingPathComponent(".importing-stale-copy")
        try fm.createDirectory(at: orphan1.appendingPathComponent("press"), withIntermediateDirectories: true)
        try Data([1, 2, 3]).write(to: orphan1.appendingPathComponent("press/partial.wav"))
        try fm.createDirectory(at: orphan2, withIntermediateDirectories: true)

        let library = PackLibrary(customPacksDirectoryOverride: customDir, rollbackDirectoryOverride: rollbackDir)
        library.reload()

        XCTAssertFalse(fm.fileExists(atPath: orphan1.path))
        XCTAssertFalse(fm.fileExists(atPath: orphan2.path))
        XCTAssertTrue(fm.fileExists(atPath: validPackDir.path))
        XCTAssertNotNil(library.pack(withId: "valid-custom"))
    }

    func testPackLibraryUndoRollbackAndTimedCommit() throws {
        let fm = FileManager.default
        let root = fm.temporaryDirectory.appendingPathComponent("klickr-undo-\(UUID().uuidString)")
        let sourceDir = root.appendingPathComponent("Source")
        let customDir = root.appendingPathComponent("CustomPacks")
        let rollbackDir = root.appendingPathComponent("Rollback")
        try fm.createDirectory(at: customDir, withIntermediateDirectories: true)
        try fm.createDirectory(at: rollbackDir, withIntermediateDirectories: true)
        defer { try? fm.removeItem(at: root) }

        let packId = "undo-test-pack"
        try createMinimalPackFolder(at: sourceDir, id: packId, name: "Undo Test")

        let library = PackLibrary(customPacksDirectoryOverride: customDir, rollbackDirectoryOverride: rollbackDir)
        library.reload()
        let imported = try library.importCustomPack(from: sourceDir)
        XCTAssertEqual(imported.id, packId)
        XCTAssertNotNil(library.pack(withId: packId))

        // 1. Begin timed removal -> pack leaves customDir and moves to rollbackDir
        let rollback = try library.beginTimedRemoval(id: packId, wasSelected: true, undoWindow: 5.0)
        XCTAssertNil(library.pack(withId: packId))
        XCTAssertFalse(fm.fileExists(atPath: customDir.appendingPathComponent(packId).path))
        XCTAssertTrue(fm.fileExists(atPath: rollback.rollbackURL.path))
        XCTAssertEqual(library.pendingRollback?.pack.id, packId)

        // 2. Undo restores pack back into customDir and clears rollback temp dir
        let restored = try library.undoPendingRemoval()
        XCTAssertEqual(restored?.pack.id, packId)
        XCTAssertEqual(restored?.wasSelected, true)
        XCTAssertNotNil(library.pack(withId: packId))
        XCTAssertTrue(fm.fileExists(atPath: customDir.appendingPathComponent(packId).appendingPathComponent("press/alpha_1.wav").path))
        XCTAssertFalse(fm.fileExists(atPath: rollback.rollbackURL.path))
        XCTAssertNil(library.pendingRollback)

        // 3. Timed auto-commit deletes rollback folder after undo window expires
        let secondRollback = try library.beginTimedRemoval(id: packId, wasSelected: false, undoWindow: 0.1)
        XCTAssertNil(library.pack(withId: packId))
        XCTAssertTrue(fm.fileExists(atPath: secondRollback.rollbackURL.path))

        let deadline = Date().addingTimeInterval(1.5)
        while library.pendingRollback != nil && Date() < deadline {
            RunLoop.current.run(until: Date().addingTimeInterval(0.02))
        }
        XCTAssertNil(library.pendingRollback)
        XCTAssertFalse(fm.fileExists(atPath: secondRollback.rollbackURL.path))
        XCTAssertFalse(fm.fileExists(atPath: customDir.appendingPathComponent(packId).path))
    }

    func testPackLibraryAudioMetadataCapsRejectBogusHeaders() throws {
        XCTAssertTrue(PackLibrary.isValidAudioMetadata(sampleRate: 44_100, channelCount: 2, frameLength: 44_100))
        XCTAssertTrue(PackLibrary.isValidAudioMetadata(sampleRate: 192_000, channelCount: 8, frameLength: 192_000))
        XCTAssertFalse(PackLibrary.isValidAudioMetadata(sampleRate: 0, channelCount: 2, frameLength: 441))
        XCTAssertFalse(PackLibrary.isValidAudioMetadata(sampleRate: 400_000, channelCount: 2, frameLength: 441))
        XCTAssertFalse(PackLibrary.isValidAudioMetadata(sampleRate: 44_100, channelCount: 0, frameLength: 441))
        XCTAssertFalse(PackLibrary.isValidAudioMetadata(sampleRate: 44_100, channelCount: 16, frameLength: 441))
        XCTAssertFalse(PackLibrary.isValidAudioMetadata(sampleRate: 44_100, channelCount: 2, frameLength: 0))
        XCTAssertFalse(PackLibrary.isValidAudioMetadata(sampleRate: 44_100, channelCount: 2, frameLength: 44_100 * 20)) // > 15s

        // Craft a WAV claiming an absurd 960,000 Hz sample rate and verify import rejects it cleanly
        let fm = FileManager.default
        let root = fm.temporaryDirectory.appendingPathComponent("klickr-wav-cap-\(UUID().uuidString)")
        let badDir = root.appendingPathComponent("bad-wav")
        let customDir = root.appendingPathComponent("CustomPacks")
        let rollbackDir = root.appendingPathComponent("Rollback")
        try fm.createDirectory(at: badDir.appendingPathComponent("press"), withIntermediateDirectories: true)
        defer { try? fm.removeItem(at: root) }

        try writeTinyWAV(to: badDir.appendingPathComponent("press/alpha_1.wav"), sampleRate: 960_000)
        let manifest = """
        {
          "schemaVersion": 2,
          "id": "bad-rate-pack",
          "name": "Bad Rate",
          "type": "Linear",
          "description": "Excessive sample rate",
          "author": "Test",
          "keyGroups": ["alpha"],
          "sounds": { "press": { "alpha": ["press/alpha_1.wav"] } }
        }
        """
        try Data(manifest.utf8).write(to: badDir.appendingPathComponent("manifest.json"))

        let library = PackLibrary(customPacksDirectoryOverride: customDir, rollbackDirectoryOverride: rollbackDir)
        library.reload()
        XCTAssertThrowsError(try library.importCustomPack(from: badDir)) { error in
            guard case PackLibraryError.unreadableAudioFile = error else {
                XCTFail("Expected unreadableAudioFile, got \(error)")
                return
            }
        }
    }

    // MARK: - Velocity Timing, dt-Normalized Filter, Watchdog & Tap Pause

    func testDtNormalizedGravityLowPassFilterAndVariableIntervals() {
        // At nominal ~796 Hz, normalized alpha matches steadyAlpha (0.05).
        let nominalAlpha = GravityBaselineTracker.normalizedSteadyAlpha(dt: 1.0 / 796.0)
        XCTAssertEqual(nominalAlpha, GravityBaselineTracker.steadyAlpha, accuracy: 1e-6)

        // Slower rate (e.g. 100 Hz, dt=0.01s) produces proportionally higher smoothing alpha.
        let slowerAlpha = GravityBaselineTracker.normalizedSteadyAlpha(dt: 0.01)
        let expectedSlower = 1.0 - exp(-0.01 / GravityBaselineTracker.filterTau)
        XCTAssertEqual(slowerAlpha, expectedSlower, accuracy: 1e-6)
        XCTAssertGreaterThan(slowerAlpha, nominalAlpha)

        // Invalid dt values fall back safely.
        XCTAssertEqual(GravityBaselineTracker.normalizedSteadyAlpha(dt: 0.0), GravityBaselineTracker.steadyAlpha)
        XCTAssertEqual(GravityBaselineTracker.normalizedSteadyAlpha(dt: -1.0), GravityBaselineTracker.steadyAlpha)
        XCTAssertEqual(GravityBaselineTracker.normalizedSteadyAlpha(dt: .nan), GravityBaselineTracker.steadyAlpha)

        // Variable timestamped updates remain finite and accurately detect a 0.05g impact.
        var tracker = GravityBaselineTracker()
        var ts = 10.0
        for _ in 0..<GravityBaselineTracker.warmupSampleCount {
            ts += 0.005
            XCTAssertEqual(tracker.update(x: 0.0, y: 0.0, z: 1.0, timestamp: ts), 0.0, accuracy: 0.0001)
        }
        ts += 0.010
        let impact = tracker.update(x: 0.0, y: 0.0, z: 1.05, timestamp: ts)
        XCTAssertEqual(impact, 0.05, accuracy: 0.002)
    }

    func testAccelerometerWatchdogStallRestartAndBoundedBackoff() {
        // Never received samples while initializing after timeout -> bounded restart
        XCTAssertEqual(
            AccelerometerReader.evaluateWatchdogHealth(
                lastSampleTimestamp: 0.0,
                startedAt: 10.0,
                now: 13.0,
                currentStatus: .initializing,
                stallRestartAttempts: 0
            ),
            .restartAfterStall(attempt: 1, backoffSeconds: 1.0)
        )

        // Repeated attempts back off exponentially (1s, 2s, 4s, 8s)
        for (attempts, expectedBackoff) in [(1, 2.0), (2, 4.0), (3, 8.0)] {
            XCTAssertEqual(
                AccelerometerReader.evaluateWatchdogHealth(
                    lastSampleTimestamp: 0.0,
                    startedAt: 10.0,
                    now: 13.0,
                    currentStatus: .initializing,
                    stallRestartAttempts: attempts
                ),
                .restartAfterStall(attempt: attempts + 1, backoffSeconds: expectedBackoff)
            )
        }

        // Never-sampled sensor with exhausted budget -> unavailable
        XCTAssertEqual(
            AccelerometerReader.evaluateWatchdogHealth(
                lastSampleTimestamp: 0.0,
                startedAt: 10.0,
                now: 13.0,
                currentStatus: .initializing,
                stallRestartAttempts: AccelerometerReader.maxStallRestartAttempts
            ),
            .markUnavailable
        )

        // Active stream stalled -> triggers bounded restart on first attempt
        XCTAssertEqual(
            AccelerometerReader.evaluateWatchdogHealth(
                lastSampleTimestamp: 20.0,
                startedAt: 10.0,
                now: 23.0,
                currentStatus: .active(sampleRateHz: 800),
                stallRestartAttempts: 0
            ),
            .restartAfterStall(attempt: 1, backoffSeconds: 1.0)
        )

        // Once stall restart budget is exhausted -> marks unavailable rather than looping forever
        XCTAssertEqual(
            AccelerometerReader.evaluateWatchdogHealth(
                lastSampleTimestamp: 20.0,
                startedAt: 10.0,
                now: 23.0,
                currentStatus: .active(sampleRateHz: 800),
                stallRestartAttempts: AccelerometerReader.maxStallRestartAttempts
            ),
            .markUnavailable
        )
    }

    func testModifierKeysAndKeyRepeatsExcludedFromCadenceEWMA() {
        let classifier = VelocityClassifier()
        classifier.resetCadenceState()
        let settings = SettingsSnapshot(
            isEnabled: true,
            volume: 0.8,
            selectedPackId: "holy-panda",
            velocityMode: .cadence,
            sensitivity: 1.0,
            toneBalance: 0.0,
            releaseEnabled: true,
            releaseVolume: 0.55,
            spatialAudio: true,
            spatialWidth: 0.6,
            reverbMix: 0.0,
            pitchVariation: true,
            playModifierKeys: true,
            playKeyRepeat: true,
            autoMuteOnMic: true,
            hotkeyEnabled: true,
            excludedBundleIds: [],
            softThresholdG: 0.012,
            mediumThresholdG: 0.028,
            hardThresholdG: 0.055,
            launchAtLogin: false
        )

        // Seed steady cadence (~0.25s apart)
        _ = classifier.classify(timestamp: 100.0, keyCode: 0, keyGroup: .alpha, mode: .cadence, settings: settings)
        _ = classifier.classify(timestamp: 100.25, keyCode: 1, keyGroup: .alpha, mode: .cadence, settings: settings)
        let baselineEWMA = classifier.currentEWMAInterval

        // Rapid burst of modifier keys must NOT alter EWMA
        var t = 100.30
        for _ in 0..<10 {
            t += 0.02
            _ = classifier.classify(timestamp: t, keyCode: 56, keyGroup: .modifier, mode: .cadence, settings: settings)
        }
        XCTAssertEqual(classifier.currentEWMAInterval, baselineEWMA, accuracy: 1e-9)

        // Rapid burst of held-key repeats must NOT alter EWMA
        for _ in 0..<10 {
            t += 0.03
            _ = classifier.classify(timestamp: t, keyCode: 0, keyGroup: .alpha, mode: .cadence, settings: settings, isRepeat: true)
        }
        XCTAssertEqual(classifier.currentEWMAInterval, baselineEWMA, accuracy: 1e-9)
    }

    func testKeystrokeMonitorTapEnablePolicyAndEventTimestampResolution() {
        XCTAssertTrue(KeystrokeMonitor.shouldTapBeEnabled(for: .active))
        // Secure input disables the tap: password-field keycodes are not received.
        XCTAssertFalse(KeystrokeMonitor.shouldTapBeEnabled(for: .pausedSecureInput))
        XCTAssertFalse(KeystrokeMonitor.shouldTapBeEnabled(for: .disabled))
        XCTAssertFalse(KeystrokeMonitor.shouldTapBeEnabled(for: .pausedMicActive))
        XCTAssertFalse(KeystrokeMonitor.shouldTapBeEnabled(for: .pausedExcludedApp(appName: "Zoom")))

        let now = 5000.0
        XCTAssertEqual(KeystrokeMonitor.resolveEventTimestamp(cgTimestampNs: 0, fallbackNow: now), now)
        let hwNs = UInt64((4999.985 * 1_000_000_000.0).rounded())
        XCTAssertEqual(KeystrokeMonitor.resolveEventTimestamp(cgTimestampNs: hwNs, fallbackNow: now), 4999.985, accuracy: 1e-6)
        // Skewed clock epoch falls back safely to monotonic systemUptime
        let skewedNs = UInt64((4800.0 * 1_000_000_000.0).rounded())
        XCTAssertEqual(KeystrokeMonitor.resolveEventTimestamp(cgTimestampNs: skewedNs, fallbackNow: now), now)
    }

    func testDeferredClassificationDelayAndPeakWindow() {
        // Window spans 12ms before to 5ms after the key-down.
        let window = AccelerometerReader.peakImpactWindow(near: 100.0)
        XCTAssertEqual(window.lowerBound, 99.988, accuracy: 1e-9)
        XCTAssertEqual(window.upperBound, 100.005, accuracy: 1e-9)

        // Fresh event waits the full ~10ms so lookahead samples exist.
        XCTAssertEqual(
            AccelerometerReader.classificationDelay(eventTimestamp: 100.0, now: 100.0),
            AccelerometerReader.classificationDelaySeconds,
            accuracy: 1e-9
        )
        // Half-elapsed event waits only the remainder.
        XCTAssertEqual(
            AccelerometerReader.classificationDelay(eventTimestamp: 100.0, now: 100.006),
            0.004,
            accuracy: 1e-9
        )
        // Already-old event (callback lag) classifies immediately.
        XCTAssertEqual(
            AccelerometerReader.classificationDelay(eventTimestamp: 100.0, now: 100.050),
            0.0,
            accuracy: 1e-9
        )
    }

    func testResolveMonitorStatusPermissionHonesty() {
        // Both granted, tap absent, no fallback -> permissionRequired (surfaces Restart Required card).
        XCTAssertEqual(
            KeystrokeMonitor.resolveMonitorStatus(
                isEnabled: true, hasTap: false, hasFallback: false,
                accessibility: true, inputMonitoring: true,
                micActive: false, secureInput: false,
                excludedAppName: nil, tapErrorMessage: nil
            ),
            .permissionRequired(accessibility: true, inputMonitoring: true)
        )
        // Both granted, tap absent, fallback listening -> still surfaces Restart Required card.
        XCTAssertEqual(
            KeystrokeMonitor.resolveMonitorStatus(
                isEnabled: true, hasTap: false, hasFallback: true,
                accessibility: true, inputMonitoring: true,
                micActive: false, secureInput: false,
                excludedAppName: nil, tapErrorMessage: nil
            ),
            .permissionRequired(accessibility: true, inputMonitoring: true)
        )
        // Explicit non-permission tap error with no fallback -> error.
        XCTAssertEqual(
            KeystrokeMonitor.resolveMonitorStatus(
                isEnabled: true, hasTap: false, hasFallback: false,
                accessibility: true, inputMonitoring: true,
                micActive: false, secureInput: false,
                excludedAppName: nil,
                tapErrorMessage: "Failed to initialize event tap run loop"
            ),
            .error("Failed to initialize event tap run loop")
        )
        // Missing permission still reports permissionRequired.
        XCTAssertEqual(
            KeystrokeMonitor.resolveMonitorStatus(
                isEnabled: true, hasTap: false, hasFallback: true,
                accessibility: true, inputMonitoring: false,
                micActive: false, secureInput: false,
                excludedAppName: nil, tapErrorMessage: nil
            ),
            .permissionRequired(accessibility: true, inputMonitoring: false)
        )
        // Paused states still win over active when listening.
        XCTAssertEqual(
            KeystrokeMonitor.resolveMonitorStatus(
                isEnabled: true, hasTap: true, hasFallback: false,
                accessibility: true, inputMonitoring: true,
                micActive: false, secureInput: true,
                excludedAppName: nil, tapErrorMessage: nil
            ),
            .pausedSecureInput
        )
        // Tap thread still starting with both granted -> active, not a flash of error.
        XCTAssertEqual(
            KeystrokeMonitor.resolveMonitorStatus(
                isEnabled: true, hasTap: false, hasFallback: false,
                accessibility: true, inputMonitoring: true,
                micActive: false, secureInput: false,
                excludedAppName: nil, tapErrorMessage: nil,
                isTapStarting: true
            ),
            .active
        )
        XCTAssertEqual(
            KeystrokeMonitor.resolveMonitorStatus(
                isEnabled: false, hasTap: true, hasFallback: false,
                accessibility: true, inputMonitoring: true,
                micActive: false, secureInput: false,
                excludedAppName: nil, tapErrorMessage: nil
            ),
            .disabled
        )
    }

    func testQueuedPlaybackStaleAndMuteGuard() {
        XCTAssertTrue(SoundEngine.shouldPlayQueuedSound(
            enqueuedAt: 100.0, now: 100.010, isEnabled: true, bypassEnabled: false
        ))
        // Backlog older than the 80ms cap is dropped.
        XCTAssertFalse(SoundEngine.shouldPlayQueuedSound(
            enqueuedAt: 100.0, now: 100.100, isEnabled: true, bypassEnabled: false
        ))
        // Muted while queued is dropped; test-sound bypass still plays fresh.
        XCTAssertFalse(SoundEngine.shouldPlayQueuedSound(
            enqueuedAt: 100.0, now: 100.010, isEnabled: false, bypassEnabled: false
        ))
        XCTAssertTrue(SoundEngine.shouldPlayQueuedSound(
            enqueuedAt: 100.0, now: 100.010, isEnabled: false, bypassEnabled: true
        ))
    }

    func testPartialPackWarningNamesFailedFiles() {
        XCTAssertNil(SoundEngine.partialPackWarning(packName: "Pack", failedFileNames: []))
        let warning = SoundEngine.partialPackWarning(
            packName: "Pack",
            failedFileNames: ["a.wav", "b.wav", "c.wav", "d.wav"]
        )
        XCTAssertEqual(
            warning,
            "Sound pack 'Pack' loaded with 4 unreadable file(s): a.wav, b.wav, c.wav (+1 more)."
        )
    }

    // MARK: - Helpers

    private func createMinimalPackFolder(at dir: URL, id: String, name: String) throws {
        let fm = FileManager.default
        let pressDir = dir.appendingPathComponent("press")
        try fm.createDirectory(at: pressDir, withIntermediateDirectories: true)
        try writeTinyWAV(to: pressDir.appendingPathComponent("alpha_1.wav"), sampleRate: 44_100)

        let manifest = """
        {
          "schemaVersion": 2,
          "id": "\(id)",
          "name": "\(name)",
          "type": "Linear",
          "description": "Test pack",
          "author": "Klickr Tests",
          "license": "MIT",
          "keyGroups": ["alpha"],
          "sounds": { "press": { "alpha": ["press/alpha_1.wav"] } }
        }
        """
        try Data(manifest.utf8).write(to: dir.appendingPathComponent("manifest.json"))
    }

    private func writeTinyWAV(to url: URL, sampleRate: UInt32) throws {
        let channels: UInt16 = 2
        let bitsPerSample: UInt16 = 16
        let frameCount = 441
        let dataSize = UInt32(frameCount * Int(channels) * Int(bitsPerSample / 8))
        let byteRate = sampleRate * UInt32(channels) * UInt32(bitsPerSample / 8)
        let blockAlign = channels * (bitsPerSample / 8)

        var data = Data()
        data.append(contentsOf: "RIFF".utf8)
        appendUInt32LE(36 + dataSize, to: &data)
        data.append(contentsOf: "WAVE".utf8)
        data.append(contentsOf: "fmt ".utf8)
        appendUInt32LE(16, to: &data)
        appendUInt16LE(1, to: &data)
        appendUInt16LE(channels, to: &data)
        appendUInt32LE(sampleRate, to: &data)
        appendUInt32LE(byteRate, to: &data)
        appendUInt16LE(blockAlign, to: &data)
        appendUInt16LE(bitsPerSample, to: &data)
        data.append(contentsOf: "data".utf8)
        appendUInt32LE(dataSize, to: &data)

        for i in 0..<frameCount {
            let env = 1.0 - (Double(i) / Double(frameCount))
            let sample = Int16(sin(Double(i) * 0.15) * 10_000.0 * env)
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
