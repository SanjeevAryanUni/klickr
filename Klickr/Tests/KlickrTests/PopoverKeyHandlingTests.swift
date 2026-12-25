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
}
