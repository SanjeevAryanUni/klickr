import Foundation

public enum VelocityTier: String, CaseIterable, Codable, Sendable {
    case soft
    case medium
    case hard
    case slam

    public var displayName: String {
        switch self {
        case .soft: return "Soft"
        case .medium: return "Medium"
        case .hard: return "Hard"
        case .slam: return "Slam"
        }
    }

    public var index: Int {
        switch self {
        case .soft: return 1
        case .medium: return 2
        case .hard: return 3
        case .slam: return 4
        }
    }
}
