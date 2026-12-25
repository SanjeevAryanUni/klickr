import XCTest
@testable import KlickrCore

final class KeyGroupTests: XCTestCase {
    func testKeyCodeMappingCoreGroups() {
        // Space
        XCTAssertEqual(KeyGroup.from(keyCode: 49), .space)

        // Return / Enter
        XCTAssertEqual(KeyGroup.from(keyCode: 36), .enter)
        XCTAssertEqual(KeyGroup.from(keyCode: 76), .enter)

        // Backspace / Forward Delete
        XCTAssertEqual(KeyGroup.from(keyCode: 51), .backspace)
        XCTAssertEqual(KeyGroup.from(keyCode: 117), .backspace)

        // Alpha & punctuation keys
        let alphaCodes: [UInt16] = [0, 1, 2, 12, 13, 14, 15, 34, 38, 40, 45, 46]
        for code in alphaCodes {
            XCTAssertEqual(KeyGroup.from(keyCode: code), .alpha, "Expected .alpha for keyCode \(code)")
        }
    }

    func testKeyCodeMappingModifiers() {
        let modifierCodes: [UInt16] = [54, 55, 56, 57, 58, 59, 60, 61, 62, 63]
        for code in modifierCodes {
            XCTAssertEqual(KeyGroup.from(keyCode: code), .modifier, "Expected .modifier for keyCode \(code)")
        }
    }

    func testKeyCodeMappingNavigation() {
        let navigationCodes: [UInt16] = [48, 53, 115, 116, 119, 121, 123, 124, 125, 126]
        for code in navigationCodes {
            XCTAssertEqual(KeyGroup.from(keyCode: code), .navigation, "Expected .navigation for keyCode \(code)")
        }
    }

    func testHIDUsageMapping() {
        // USB HID Usage Page 0x07 (Keyboard/Keypad)
        XCTAssertEqual(KeyGroup.from(hidUsage: 0x04), .alpha)     // 'a'
        XCTAssertEqual(KeyGroup.from(hidUsage: 0x1D), .alpha)     // 'z'
        XCTAssertEqual(KeyGroup.from(hidUsage: 0x2C), .space)     // Spacebar
        XCTAssertEqual(KeyGroup.from(hidUsage: 0x28), .enter)     // Return
        XCTAssertEqual(KeyGroup.from(hidUsage: 0x58), .enter)     // Keypad Enter
        XCTAssertEqual(KeyGroup.from(hidUsage: 0x2A), .backspace) // Backspace
        XCTAssertEqual(KeyGroup.from(hidUsage: 0x4C), .backspace) // Delete Forward
        XCTAssertEqual(KeyGroup.from(hidUsage: 0xE0), .modifier)  // Left Control
        XCTAssertEqual(KeyGroup.from(hidUsage: 0xE1), .modifier)  // Left Shift
        XCTAssertEqual(KeyGroup.from(hidUsage: 0xE3), .modifier)  // Left GUI
        XCTAssertEqual(KeyGroup.from(hidUsage: 0xE7), .modifier)  // Right GUI
        XCTAssertEqual(KeyGroup.from(hidUsage: 0x2B), .navigation) // Tab
        XCTAssertEqual(KeyGroup.from(hidUsage: 0x29), .navigation) // Escape
        XCTAssertEqual(KeyGroup.from(hidUsage: 0x4F), .navigation) // Right Arrow
        XCTAssertEqual(KeyGroup.from(hidUsage: 0x50), .navigation) // Left Arrow
    }

    func testPanPositionBoundsAndSymmetry() {
        for code: UInt16 in 0...130 {
            let pan = KeyGroup.panPosition(for: code)
            XCTAssertGreaterThanOrEqual(pan, -0.35, "Pan below lower bound for keyCode \(code): \(pan)")
            XCTAssertLessThanOrEqual(pan, 0.35, "Pan above upper bound for keyCode \(code): \(pan)")
            XCTAssertFalse(pan.isNaN, "Pan is NaN for keyCode \(code)")
        }

        // Left-side keys negative
        XCTAssertLessThan(KeyGroup.panPosition(for: 0), 0.0)   // A
        XCTAssertLessThan(KeyGroup.panPosition(for: 12), 0.0)  // Q
        XCTAssertLessThan(KeyGroup.panPosition(for: 6), 0.0)   // Z
        XCTAssertLessThan(KeyGroup.panPosition(for: 56), 0.0)  // Left Shift

        // Center keys at 0.0
        XCTAssertEqual(KeyGroup.panPosition(for: 49), 0.0, accuracy: 0.001) // Space
        XCTAssertEqual(KeyGroup.panPosition(for: 5), 0.0, accuracy: 0.05)   // G
        XCTAssertEqual(KeyGroup.panPosition(for: 4), 0.0, accuracy: 0.05)   // H

        // Right-side keys positive
        XCTAssertGreaterThan(KeyGroup.panPosition(for: 36), 0.0) // Return
        XCTAssertGreaterThan(KeyGroup.panPosition(for: 51), 0.0) // Backspace
        XCTAssertGreaterThan(KeyGroup.panPosition(for: 31), 0.0) // O
        XCTAssertGreaterThan(KeyGroup.panPosition(for: 35), 0.0) // P
        XCTAssertGreaterThan(KeyGroup.panPosition(for: 60), 0.0) // Right Shift
    }

    func testVelocityTierProperties() {
        XCTAssertEqual(VelocityTier.allCases, [.soft, .medium, .hard, .slam])
        XCTAssertEqual(VelocityTier.soft.index, 1)
        XCTAssertEqual(VelocityTier.medium.index, 2)
        XCTAssertEqual(VelocityTier.hard.index, 3)
        XCTAssertEqual(VelocityTier.slam.index, 4)
        XCTAssertEqual(VelocityTier.soft.displayName, "Soft")
        XCTAssertEqual(VelocityTier.medium.displayName, "Medium")
        XCTAssertEqual(VelocityTier.hard.displayName, "Hard")
        XCTAssertEqual(VelocityTier.slam.displayName, "Slam")
    }
}
