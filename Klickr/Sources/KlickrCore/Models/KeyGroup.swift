import Foundation

public enum KeyPhase: String, CaseIterable, Codable, Sendable {
    case press
    case release
}

public enum KeyGroup: String, CaseIterable, Codable, Sendable {
    case alpha
    case modifier
    case space
    case enter
    case backspace
    case navigation

    public static func from(keyCode: UInt16) -> KeyGroup {
        switch keyCode {
        case 49: // Space
            return .space

        case 36, 76: // Return, Keypad Enter
            return .enter

        case 51, 117: // Delete / Backspace, Forward Delete
            return .backspace

        case 54, 55, // Command (Right, Left)
             56, 60, // Shift (Left, Right)
             57,     // Caps Lock
             58, 61, // Option (Left, Right)
             59, 62, // Control (Left, Right)
             63:     // Fn / Globe
            return .modifier

        case 48,            // Tab
             53,            // Escape
             115, 119,      // Home, End
             116, 121,      // Page Up, Page Down
             123, 124, 125, 126: // Left, Right, Down, Up arrows
            return .navigation

        default:
            return .alpha
        }
    }

    /// Ergonomic QWERTY horizontal stereo pan map in `-0.35...0.35`.
    /// Left-hand keys pan negative, center keys (G/H/Space/B/Y/6) sit at 0.0,
    /// and right-hand keys (including Return and Backspace) pan positive.
    public static func panPosition(for keyCode: UInt16) -> Float {
        switch keyCode {
        // Center column
        case 49, // Space
             5,  // G
             4,  // H
             11, // B
             16, // Y
             22, // 6
             97: // F6
            return 0.0

        // Number row (left -> right)
        case 50: return -0.35 // ` ~
        case 18: return -0.32 // 1
        case 19: return -0.26 // 2
        case 20: return -0.19 // 3
        case 21: return -0.13 // 4
        case 23: return -0.06 // 5
        case 26: return  0.06 // 7
        case 28: return  0.13 // 8
        case 25: return  0.19 // 9
        case 29: return  0.25 // 0
        case 27: return  0.30 // -
        case 24: return  0.33 // =
        case 51: return  0.35 // Backspace / Delete

        // QWERTY row (left -> right)
        case 48: return -0.35 // Tab
        case 12: return -0.29 // Q
        case 13: return -0.23 // W
        case 14: return -0.17 // E
        case 15: return -0.11 // R
        case 17: return -0.05 // T
        case 32: return  0.06 // U
        case 34: return  0.13 // I
        case 31: return  0.19 // O
        case 35: return  0.25 // P
        case 33: return  0.30 // [
        case 30: return  0.33 // ]
        case 42: return  0.35 // \

        // Home row (left -> right)
        case 57: return -0.35 // Caps Lock
        case 0:  return -0.29 // A
        case 1:  return -0.22 // S
        case 2:  return -0.15 // D
        case 3:  return -0.08 // F
        case 38: return  0.08 // J
        case 40: return  0.15 // K
        case 37: return  0.22 // L
        case 41: return  0.28 // ;
        case 39: return  0.32 // '
        case 36: return  0.35 // Return

        // Bottom letter row (left -> right)
        case 56: return -0.35 // Left Shift
        case 6:  return -0.25 // Z
        case 7:  return -0.18 // X
        case 8:  return -0.11 // C
        case 9:  return -0.05 // V
        case 45: return  0.06 // N
        case 46: return  0.13 // M
        case 43: return  0.19 // ,
        case 47: return  0.25 // .
        case 44: return  0.30 // /
        case 60: return  0.35 // Right Shift

        // Bottom modifier row
        case 63: return -0.35 // Fn / Globe
        case 59: return -0.32 // Left Control
        case 58: return -0.25 // Left Option
        case 55: return -0.17 // Left Command
        case 54: return  0.17 // Right Command
        case 61: return  0.25 // Right Option
        case 62: return  0.32 // Right Control

        // Escape & Function row
        case 53:  return -0.35 // Escape
        case 122: return -0.30 // F1
        case 120: return -0.24 // F2
        case 99:  return -0.18 // F3
        case 118: return -0.12 // F4
        case 96:  return -0.06 // F5
        case 98:  return  0.06 // F7
        case 100: return  0.12 // F8
        case 101: return  0.18 // F9
        case 109: return  0.24 // F10
        case 103: return  0.30 // F11
        case 111: return  0.34 // F12

        // Navigation & Arrow cluster
        case 123: return 0.24 // Left Arrow
        case 115: return 0.28 // Home
        case 117: return 0.28 // Forward Delete
        case 125: return 0.29 // Down Arrow
        case 126: return 0.29 // Up Arrow
        case 119: return 0.30 // End
        case 116: return 0.33 // Page Up
        case 121: return 0.34 // Page Down
        case 124: return 0.34 // Right Arrow

        // Keypad
        case 76:  return 0.35 // Keypad Enter
        case 65, 67, 69, 71, 75, 78, 81, 82, 83, 84, 85, 86, 87, 88, 89, 91, 92:
            return 0.32

        default:
            return 0.0
        }
    }

    public static func from(hidUsage: UInt32) -> KeyGroup {
        switch hidUsage {
        case 0x2C: // Spacebar
            return .space

        case 0x28, 0x58: // Return, Keypad Enter
            return .enter

        case 0x2A, 0x4C: // Backspace, Delete Forward
            return .backspace

        case 0xE0...0xE7, // Left/Right Ctrl, Shift, Alt, GUI (Cmd)
             0x39:        // Caps Lock
            return .modifier

        case 0x2B,        // Tab
             0x29,        // Escape
             0x4A, 0x4D,  // Home, End
             0x4B, 0x4E,  // Page Up, Page Down
             0x4F, 0x50, 0x51, 0x52: // Right, Left, Down, Up arrows
            return .navigation

        default:
            return .alpha
        }
    }

    /// Maps common USB HID keyboard usages (Usage Page 0x07) to macOS virtual keyCodes.
    public static func keyCode(fromHIDUsage hidUsage: UInt32) -> UInt16? {
        switch hidUsage {
        case 0x04: return 0   // A
        case 0x05: return 11  // B
        case 0x06: return 8   // C
        case 0x07: return 2   // D
        case 0x08: return 14  // E
        case 0x09: return 3   // F
        case 0x0A: return 5   // G
        case 0x0B: return 4   // H
        case 0x0C: return 34  // I
        case 0x0D: return 38  // J
        case 0x0E: return 40  // K
        case 0x0F: return 37  // L
        case 0x10: return 46  // M
        case 0x11: return 45  // N
        case 0x12: return 31  // O
        case 0x13: return 35  // P
        case 0x14: return 12  // Q
        case 0x15: return 15  // R
        case 0x16: return 1   // S
        case 0x17: return 17  // T
        case 0x18: return 32  // U
        case 0x19: return 9   // V
        case 0x1A: return 13  // W
        case 0x1B: return 7   // X
        case 0x1C: return 16  // Y
        case 0x1D: return 6   // Z
        case 0x1E: return 18  // 1
        case 0x1F: return 19  // 2
        case 0x20: return 20  // 3
        case 0x21: return 21  // 4
        case 0x22: return 23  // 5
        case 0x23: return 22  // 6
        case 0x24: return 26  // 7
        case 0x25: return 28  // 8
        case 0x26: return 25  // 9
        case 0x27: return 29  // 0
        case 0x28: return 36  // Return
        case 0x29: return 53  // Escape
        case 0x2A: return 51  // Backspace
        case 0x2B: return 48  // Tab
        case 0x2C: return 49  // Space
        case 0x2D: return 27  // -
        case 0x2E: return 24  // =
        case 0x2F: return 33  // [
        case 0x30: return 30  // ]
        case 0x31: return 42  // \
        case 0x33: return 41  // ;
        case 0x34: return 39  // '
        case 0x35: return 50  // `
        case 0x36: return 43  // ,
        case 0x37: return 47  // .
        case 0x38: return 44  // /
        case 0x39: return 57  // Caps Lock
        case 0x4A: return 115 // Home
        case 0x4B: return 116 // Page Up
        case 0x4C: return 117 // Forward Delete
        case 0x4D: return 119 // End
        case 0x4E: return 121 // Page Down
        case 0x4F: return 124 // Right Arrow
        case 0x50: return 123 // Left Arrow
        case 0x51: return 125 // Down Arrow
        case 0x52: return 126 // Up Arrow
        case 0x58: return 76  // Keypad Enter
        case 0xE0: return 59  // Left Control
        case 0xE1: return 56  // Left Shift
        case 0xE2: return 58  // Left Option
        case 0xE3: return 55  // Left Command
        case 0xE4: return 62  // Right Control
        case 0xE5: return 60  // Right Shift
        case 0xE6: return 61  // Right Option
        case 0xE7: return 54  // Right Command
        default: return nil
        }
    }
}
