import XCTest
import CoreGraphics
@testable import KlickrCore

final class KeystrokeMonitorStateTests: XCTestCase {
    private let devLeftShift: UInt64   = 0x0000_0002
    private let devRightShift: UInt64  = 0x0000_0004
    private let devLeftCommand: UInt64 = 0x0000_0008
    private let devRightCommand: UInt64 = 0x0000_0010

    func testNormalPressRepeatSuppressionAndRelease() {
        var tracker = KeyStateTracker()

        // First press plays
        let down = tracker.handleKeyDown(keyCode: 0, isAutoRepeat: false, playKeyRepeat: false)
        XCTAssertEqual(down, KeyEventDecision(phase: .press, shouldPlay: true, isRepeat: false))

        // OS autorepeat suppressed when playKeyRepeat == false
        XCTAssertNil(tracker.handleKeyDown(keyCode: 0, isAutoRepeat: true, playKeyRepeat: false))
        // Duplicate non-repeat keyDown while still held also suppressed
        XCTAssertNil(tracker.handleKeyDown(keyCode: 0, isAutoRepeat: false, playKeyRepeat: false))

        // Autorepeat plays when playKeyRepeat == true
        let rep = tracker.handleKeyDown(keyCode: 0, isAutoRepeat: true, playKeyRepeat: true)
        XCTAssertEqual(rep, KeyEventDecision(phase: .press, shouldPlay: true, isRepeat: true))

        // Release plays when releaseEnabled == true
        let up = tracker.handleKeyUp(keyCode: 0, releaseEnabled: true)
        XCTAssertEqual(up, KeyEventDecision(phase: .release, shouldPlay: true, isRepeat: false))

        // Orphan release ignored
        XCTAssertNil(tracker.handleKeyUp(keyCode: 0, releaseEnabled: true))
    }

    func testKeyUpRespectsReleaseEnabledFlag() {
        var tracker = KeyStateTracker()
        _ = tracker.handleKeyDown(keyCode: 49, isAutoRepeat: false, playKeyRepeat: false)

        let up = tracker.handleKeyUp(keyCode: 49, releaseEnabled: false)
        XCTAssertEqual(up, KeyEventDecision(phase: .release, shouldPlay: false, isRepeat: false))
        XCTAssertTrue(tracker.pressedKeys.isEmpty)
    }

    func testLeftAndRightModifierDisambiguation() {
        var tracker = KeyStateTracker()

        // Left Shift down (keyCode 56)
        let leftShiftDownFlags = CGEventFlags(rawValue: CGEventFlags.maskShift.rawValue | devLeftShift)
        let d1 = tracker.handleFlagsChanged(keyCode: 56, flags: leftShiftDownFlags, playModifierKeys: true, releaseEnabled: true)
        XCTAssertEqual(d1, KeyEventDecision(phase: .press, shouldPlay: true, isRepeat: false))

        // Right Shift down while Left Shift still held (keyCode 60)
        let bothShiftFlags = CGEventFlags(rawValue: CGEventFlags.maskShift.rawValue | devLeftShift | devRightShift)
        let d2 = tracker.handleFlagsChanged(keyCode: 60, flags: bothShiftFlags, playModifierKeys: true, releaseEnabled: true)
        XCTAssertEqual(d2, KeyEventDecision(phase: .press, shouldPlay: true, isRepeat: false))

        // Right Shift up while Left Shift still held
        let d3 = tracker.handleFlagsChanged(keyCode: 60, flags: leftShiftDownFlags, playModifierKeys: true, releaseEnabled: true)
        XCTAssertEqual(d3, KeyEventDecision(phase: .release, shouldPlay: true, isRepeat: false))

        // Left Shift up
        let d4 = tracker.handleFlagsChanged(keyCode: 56, flags: [], playModifierKeys: true, releaseEnabled: true)
        XCTAssertEqual(d4, KeyEventDecision(phase: .release, shouldPlay: true, isRepeat: false))
        XCTAssertTrue(tracker.pressedKeys.isEmpty)
    }

    func testCommandModifierHonorsPlayModifierAndReleaseSettings() {
        var tracker = KeyStateTracker()

        let leftCmd = CGEventFlags(rawValue: CGEventFlags.maskCommand.rawValue | devLeftCommand)
        let pressMuted = tracker.handleFlagsChanged(keyCode: 55, flags: leftCmd, playModifierKeys: false, releaseEnabled: true)
        XCTAssertEqual(pressMuted, KeyEventDecision(phase: .press, shouldPlay: false, isRepeat: false))

        let rightCmd = CGEventFlags(rawValue: CGEventFlags.maskCommand.rawValue | devLeftCommand | devRightCommand)
        let rightPress = tracker.handleFlagsChanged(keyCode: 54, flags: rightCmd, playModifierKeys: true, releaseEnabled: false)
        XCTAssertEqual(rightPress, KeyEventDecision(phase: .press, shouldPlay: true, isRepeat: false))

        let rightRelease = tracker.handleFlagsChanged(keyCode: 54, flags: leftCmd, playModifierKeys: true, releaseEnabled: false)
        XCTAssertEqual(rightRelease, KeyEventDecision(phase: .release, shouldPlay: false, isRepeat: false))
    }

    func testCapsLockEachTransitionIsDiscretePress() {
        var tracker = KeyStateTracker()

        let on = tracker.handleFlagsChanged(keyCode: 57, flags: [.maskAlphaShift], playModifierKeys: true, releaseEnabled: true)
        XCTAssertEqual(on, KeyEventDecision(phase: .press, shouldPlay: true, isRepeat: false))

        // Unchanged flags emit nil
        let unchanged = tracker.handleFlagsChanged(keyCode: 57, flags: [.maskAlphaShift], playModifierKeys: true, releaseEnabled: true)
        XCTAssertNil(unchanged)

        let off = tracker.handleFlagsChanged(keyCode: 57, flags: [], playModifierKeys: true, releaseEnabled: true)
        XCTAssertEqual(off, KeyEventDecision(phase: .press, shouldPlay: true, isRepeat: false))
    }

    func testCapsLockInitialOnStateAndReset() {
        var tracker = KeyStateTracker(initialModifierFlags: [.maskAlphaShift])

        // First tap turns Caps Lock OFF and must still emit a discrete press.
        let off = tracker.handleFlagsChanged(keyCode: 57, flags: [], playModifierKeys: true, releaseEnabled: true)
        XCTAssertEqual(off, KeyEventDecision(phase: .press, shouldPlay: true, isRepeat: false))

        // Resetting with Caps Lock already ON re-seeds previousModifierFlags cleanly.
        tracker.reset(initialModifierFlags: [.maskAlphaShift])
        let offAgain = tracker.handleFlagsChanged(keyCode: 57, flags: [], playModifierKeys: true, releaseEnabled: true)
        XCTAssertEqual(offAgain, KeyEventDecision(phase: .press, shouldPlay: true, isRepeat: false))
    }

    func testSetupAppearsOnceOnlyWhenNeeded() {
        for flags in 0..<16 {
            XCTAssertEqual(AppDelegate.shouldPresentSetup(
                enabled: flags & 1 != 0, alreadyShown: flags & 2 != 0,
                hasTap: flags & 4 != 0, inputMonitoring: flags & 8 != 0
            ), flags == 1)
        }
    }

    func testNoGlobalListenerAttemptBeforePermission() {
        XCTAssertFalse(KeystrokeMonitor.canAttemptListening(accessibility: false, inputMonitoring: false))
        XCTAssertTrue(KeystrokeMonitor.canAttemptListening(accessibility: false, inputMonitoring: true))
        XCTAssertTrue(KeystrokeMonitor.canAttemptListening(accessibility: true, inputMonitoring: false))
        XCTAssertTrue(KeystrokeMonitor.canAttemptListening(accessibility: true, inputMonitoring: true))
    }

    func testIsExcludedAppMatching() {
        let list = ["com.apple.Terminal", "us.zoom.xos"]
        XCTAssertTrue(KeystrokeMonitor.isExcludedApp(bundleId: "com.apple.Terminal", excludedBundleIds: list))
        XCTAssertTrue(KeystrokeMonitor.isExcludedApp(bundleId: " us.zoom.xos ", excludedBundleIds: list))
        XCTAssertFalse(KeystrokeMonitor.isExcludedApp(bundleId: "com.apple.Safari", excludedBundleIds: list))
        XCTAssertFalse(KeystrokeMonitor.isExcludedApp(bundleId: nil, excludedBundleIds: list))
        XCTAssertFalse(KeystrokeMonitor.isExcludedApp(bundleId: "   ", excludedBundleIds: list))
    }

    func testKeyCodeFromHIDUsageRoundTrip() {
        XCTAssertEqual(KeyGroup.keyCode(fromHIDUsage: 0x04), 0)  // A
        XCTAssertEqual(KeyGroup.keyCode(fromHIDUsage: 0x2C), 49) // Space
        XCTAssertEqual(KeyGroup.keyCode(fromHIDUsage: 0x28), 36) // Return
        XCTAssertEqual(KeyGroup.keyCode(fromHIDUsage: 0x2A), 51) // Backspace
    }

    func testNeedsRestartForPermissionsOnlyWhenBothGrantedWithoutTap() {
        XCTAssertTrue(KeystrokeMonitor.needsRestartForPermissions(accessibility: true, inputMonitoring: true, hasActiveTap: false))
        XCTAssertFalse(KeystrokeMonitor.needsRestartForPermissions(accessibility: true, inputMonitoring: true, hasActiveTap: true))
        XCTAssertFalse(KeystrokeMonitor.needsRestartForPermissions(accessibility: true, inputMonitoring: false, hasActiveTap: false))
        XCTAssertFalse(KeystrokeMonitor.needsRestartForPermissions(accessibility: false, inputMonitoring: true, hasActiveTap: false))
        XCTAssertFalse(KeystrokeMonitor.needsRestartForPermissions(accessibility: false, inputMonitoring: false, hasActiveTap: false))
    }

    func testShouldProcessLocalKeyDownDeduplicatesMatchingTimestampAndKeyCode() {
        let monitor = KeystrokeMonitor.shared
        let ts = 1234.5678
        XCTAssertTrue(monitor.shouldProcessLocalKeyDown(keyCode: 0, eventTimestamp: ts))
        XCTAssertFalse(monitor.shouldProcessLocalKeyDown(keyCode: 0, eventTimestamp: ts))
        XCTAssertTrue(monitor.shouldProcessLocalKeyDown(keyCode: 1, eventTimestamp: ts))
        XCTAssertTrue(monitor.shouldProcessLocalKeyDown(keyCode: 1, eventTimestamp: ts + 0.01))
    }
}
