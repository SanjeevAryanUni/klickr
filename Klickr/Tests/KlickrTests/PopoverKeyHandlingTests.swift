import XCTest
@testable import KlickrCore

final class PopoverKeyHandlingTests: XCTestCase {
    @MainActor
    func testPrintableKeysSwallowedWhenNoTextInputFocused() {
        // 'a' (0), 's' (1), 'j' (38), Space (49), Return (36)
        for keyCode: UInt16 in [0, 1, 38, 49, 36, 76, 51] {
            XCTAssertEqual(
                AppDelegate.keyDownAction(
                    keyCode: keyCode,
                    hasCommandOrControl: false,
                    isTextInputFocused: false,
                    isInteractiveControlFocused: false
                ),
                .swallow,
                "Expected keyCode \(keyCode) to be swallowed silently (no NSBeep)"
            )
            XCTAssertTrue(
                AppDelegate.shouldSwallowKeyDown(
                    keyCode: keyCode,
                    hasCommandOrControl: false,
                    isTextInputFocused: false,
                    isInteractiveControlFocused: false
                )
            )
        }
    }

    @MainActor
    func testCommandAndControlShortcutsAlwaysPassThrough() {
        for keyCode: UInt16 in [0, 12, 13, 46, 49, 53] {
            XCTAssertEqual(
                AppDelegate.keyDownAction(
                    keyCode: keyCode,
                    hasCommandOrControl: true,
                    isTextInputFocused: false,
                    isInteractiveControlFocused: false
                ),
                .passThrough
            )
            XCTAssertFalse(
                AppDelegate.shouldSwallowKeyDown(
                    keyCode: keyCode,
                    hasCommandOrControl: true,
                    isTextInputFocused: false,
                    isInteractiveControlFocused: false
                )
            )
        }
    }

    @MainActor
    func testTextInputFocusedPassesAllKeysThrough() {
        for keyCode: UInt16 in [0, 36, 48, 49, 51, 53, 123, 124] {
            XCTAssertEqual(
                AppDelegate.keyDownAction(
                    keyCode: keyCode,
                    hasCommandOrControl: false,
                    isTextInputFocused: true,
                    isInteractiveControlFocused: false
                ),
                .passThrough
            )
        }
    }

    @MainActor
    func testTabPassesThroughAndEscapeClosesPopover() {
        XCTAssertEqual(
            AppDelegate.keyDownAction(
                keyCode: 48, // Tab
                hasCommandOrControl: false,
                isTextInputFocused: false,
                isInteractiveControlFocused: false
            ),
            .passThrough
        )

        XCTAssertEqual(
            AppDelegate.keyDownAction(
                keyCode: 53, // Escape
                hasCommandOrControl: false,
                isTextInputFocused: false,
                isInteractiveControlFocused: false
            ),
            .closePopover
        )
        XCTAssertTrue(
            AppDelegate.shouldSwallowKeyDown(
                keyCode: 53,
                hasCommandOrControl: false,
                isTextInputFocused: false,
                isInteractiveControlFocused: false
            )
        )
    }

    @MainActor
    func testInteractiveControlPassesNavKeysAndSwallowsLetters() {
        // Space (49), Return (36), Keypad Enter (76), Arrows (123–126)
        for navCode: UInt16 in [49, 36, 76, 123, 124, 125, 126] {
            XCTAssertEqual(
                AppDelegate.keyDownAction(
                    keyCode: navCode,
                    hasCommandOrControl: false,
                    isTextInputFocused: false,
                    isInteractiveControlFocused: true
                ),
                .passThrough,
                "Expected nav keyCode \(navCode) to pass through to focused control"
            )
        }

        // Typing letters while a button/slider has focus must NOT trigger NSBeep
        for letterCode: UInt16 in [0, 11, 34, 46] {
            XCTAssertEqual(
                AppDelegate.keyDownAction(
                    keyCode: letterCode,
                    hasCommandOrControl: false,
                    isTextInputFocused: false,
                    isInteractiveControlFocused: true
                ),
                .swallow
            )
        }
    }

    @MainActor
    func testInteractiveAccessibilityRolesIncludePlainSwiftUIControls() {
        XCTAssertTrue(AppDelegate.isInteractiveAccessibilityRole(.button))
        XCTAssertTrue(AppDelegate.isInteractiveAccessibilityRole(.checkBox))
        XCTAssertTrue(AppDelegate.isInteractiveAccessibilityRole(.slider))
        XCTAssertTrue(AppDelegate.isInteractiveAccessibilityRole(.popUpButton))
        XCTAssertTrue(AppDelegate.isInteractiveAccessibilityRole(NSAccessibility.Role(rawValue: "AXSwitch")))
        XCTAssertTrue(AppDelegate.isInteractiveAccessibilityRole(NSAccessibility.Role(rawValue: "AXTab")))
        XCTAssertFalse(AppDelegate.isInteractiveAccessibilityRole(.staticText))
        XCTAssertFalse(AppDelegate.isInteractiveAccessibilityRole(.group))
        XCTAssertFalse(AppDelegate.isInteractiveAccessibilityRole(nil))
    }

    func testThresholdLabelPositionsTrackTicksAndAvoidOverlap() {
        let normal = FeelSettingsView.alignedThresholdLabelXPositions(
            width: 300,
            softPos: 0.15,
            medPos: 0.40,
            hardPos: 0.70
        )
        XCTAssertEqual(normal.soft, 45, accuracy: 0.1)
        XCTAssertEqual(normal.medium, 120, accuracy: 0.1)
        XCTAssertEqual(normal.hard, 210, accuracy: 0.1)

        // Cramped near trailing edge stays ordered and inside bounds.
        let cramped = FeelSettingsView.alignedThresholdLabelXPositions(
            width: 300,
            softPos: 0.90,
            medPos: 0.92,
            hardPos: 0.95
        )
        XCTAssertLessThanOrEqual(cramped.hard, 262.1)
        XCTAssertGreaterThanOrEqual(cramped.medium - cramped.soft, 14)
        XCTAssertGreaterThanOrEqual(cramped.hard - cramped.medium, 14)
    }

    func testVintageFilterIncludesSkcmBlueAlps() {
        let alps = SoundPack(
            id: "skcm-blue-alps",
            name: "SKCM Blue Alps",
            type: "Clicky",
            description: "Vintage tactile click-leaf switch prized for woody crispness.",
            author: "Test",
            keyGroups: ["alpha"]
        )
        let linear = SoundPack(
            id: "gateron-ink-black",
            name: "Gateron Ink Black",
            type: "Linear",
            description: "Smooth deep linear switch.",
            author: "Test",
            keyGroups: ["alpha"]
        )
        XCTAssertTrue(PackFilterCategory.vintage.matches(alps))
        XCTAssertTrue(PackFilterCategory.clicky.matches(alps))
        XCTAssertFalse(PackFilterCategory.vintage.matches(linear))
    }
}
