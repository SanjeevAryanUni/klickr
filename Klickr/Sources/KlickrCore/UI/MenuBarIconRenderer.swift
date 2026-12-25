import AppKit
import SwiftUI

/// Visual state reflected in Klickr's macOS menu bar icon.
public enum MenuBarIconState: Equatable, Sendable {
    case active
    case disabled
    case pausedMicActive
    case pausedSecureInput
    case pausedExcludedApp(appName: String)
    case permissionRequired
    case error(String)

    public static func from(monitorStatus: MonitorStatus, isEnabled: Bool) -> MenuBarIconState {
        if !isEnabled {
            return .disabled
        }
        switch monitorStatus {
        case .active:
            return .active
        case .disabled:
            return .disabled
        case .pausedMicActive:
            return .pausedMicActive
        case .pausedSecureInput:
            return .pausedSecureInput
        case .pausedExcludedApp(let appName):
            return .pausedExcludedApp(appName: appName)
        case .permissionRequired:
            return .permissionRequired
        case .error(let message):
            return .error(message)
        }
    }

    public var accessibilityDescription: String {
        switch self {
        case .active:
            return "Klickr — Active, mechanical keyboard sounds enabled"
        case .disabled:
            return "Klickr — Muted"
        case .pausedMicActive:
            return "Klickr — Auto-muted while microphone is active"
        case .pausedSecureInput:
            return "Klickr — Paused in password field"
        case .pausedExcludedApp(let appName):
            return "Klickr — Muted in \(appName)"
        case .permissionRequired:
            return "Klickr — Permission required"
        case .error(let message):
            return "Klickr — Error: \(message)"
        }
    }
}

/// Renders crisp, template-mode dynamic menu bar icons representing a sculpted mechanical keycap.
public enum MenuBarIconRenderer {
    public static func image(for state: MenuBarIconState) -> NSImage {
        let size = NSSize(width: 20, height: 18)
        let image = NSImage(size: size, flipped: false) { rect in
            drawKeycapIcon(in: rect, state: state)
            return true
        }
        image.isTemplate = true
        image.accessibilityDescription = state.accessibilityDescription
        return image
    }

    private static func drawKeycapIcon(in rect: NSRect, state: MenuBarIconState) {
        NSColor.black.set()

        let centeredBaseRect = NSRect(x: 2.5, y: 2.25, width: 15.0, height: 13.5)
        let centeredBasePath = NSBezierPath(roundedRect: centeredBaseRect, xRadius: 3.4, yRadius: 3.4)

        let badgedBaseRect = NSRect(x: 1.5, y: 2.6, width: 14.6, height: 13.2)
        let badgedBasePath = NSBezierPath(roundedRect: badgedBaseRect, xRadius: 3.2, yRadius: 3.2)

        switch state {
        case .active:
            // Filled crisp mechanical keycap centered in 20×18 canvas.
            centeredBasePath.fill()

            NSGraphicsContext.saveGraphicsState()
            NSGraphicsContext.current?.compositingOperation = .clear
            let dishRect = NSRect(x: 4.6, y: 5.25, width: 10.8, height: 8.6)
            let dishPath = NSBezierPath(roundedRect: dishRect, xRadius: 2.1, yRadius: 2.1)
            dishPath.lineWidth = 1.1
            dishPath.stroke()

            let barRect = NSRect(x: 7.4, y: 9.05, width: 5.2, height: 1.6)
            NSBezierPath(roundedRect: barRect, xRadius: 0.8, yRadius: 0.8).fill()
            NSGraphicsContext.restoreGraphicsState()

        case .disabled:
            // Subtle outlined centered keycap with a clean diagonal slash.
            centeredBasePath.lineWidth = 1.35
            centeredBasePath.stroke()

            let innerRect = NSRect(x: 5.3, y: 5.75, width: 9.4, height: 7.5)
            let innerPath = NSBezierPath(roundedRect: innerRect, xRadius: 1.6, yRadius: 1.6)
            innerPath.lineWidth = 0.85
            innerPath.stroke()

            // Knock-out halo behind diagonal slash for high legibility at 18pt.
            NSGraphicsContext.saveGraphicsState()
            NSGraphicsContext.current?.compositingOperation = .clear
            let halo = NSBezierPath()
            halo.move(to: NSPoint(x: 3.0, y: 15.85))
            halo.line(to: NSPoint(x: 17.0, y: 2.25))
            halo.lineWidth = 3.2
            halo.lineCapStyle = .round
            halo.stroke()
            NSGraphicsContext.restoreGraphicsState()

            let slash = NSBezierPath()
            slash.move(to: NSPoint(x: 3.3, y: 15.55))
            slash.line(to: NSPoint(x: 16.7, y: 2.55))
            slash.lineWidth = 1.5
            slash.lineCapStyle = .round
            slash.stroke()

        case .pausedMicActive:
            drawOutlinedKeycapBase(basePath: badgedBasePath)
            drawBadge(symbolName: "mic.slash.fill", center: NSPoint(x: 14.6, y: 5.5), radius: 4.5)

        case .pausedSecureInput:
            drawOutlinedKeycapBase(basePath: badgedBasePath)
            drawBadge(symbolName: "lock.fill", center: NSPoint(x: 14.6, y: 5.5), radius: 4.5)

        case .pausedExcludedApp:
            drawOutlinedKeycapBase(basePath: badgedBasePath)
            drawBadge(symbolName: "pause.fill", center: NSPoint(x: 14.6, y: 5.5), radius: 4.4)

        case .permissionRequired, .error:
            drawOutlinedKeycapBase(basePath: badgedBasePath)
            drawBadge(symbolName: "exclamationmark.triangle.fill", center: NSPoint(x: 14.6, y: 5.5), radius: 4.6)
        }
    }

    private static func drawOutlinedKeycapBase(basePath: NSBezierPath) {
        basePath.lineWidth = 1.35
        basePath.stroke()

        let dishRect = NSRect(x: 4.1, y: 6.1, width: 9.4, height: 7.2)
        let dishPath = NSBezierPath(roundedRect: dishRect, xRadius: 1.7, yRadius: 1.7)
        dishPath.lineWidth = 0.85
        dishPath.stroke()

        let barRect = NSRect(x: 6.6, y: 9.2, width: 4.4, height: 1.3)
        NSBezierPath(roundedRect: barRect, xRadius: 0.65, yRadius: 0.65).fill()
    }

    private static func drawBadge(symbolName: String, center: NSPoint, radius: CGFloat) {
        NSGraphicsContext.saveGraphicsState()
        NSGraphicsContext.current?.compositingOperation = .clear
        let cutoutRect = NSRect(
            x: center.x - radius,
            y: center.y - radius,
            width: radius * 2,
            height: radius * 2
        )
        NSBezierPath(ovalIn: cutoutRect).fill()
        NSGraphicsContext.restoreGraphicsState()

        let config = NSImage.SymbolConfiguration(pointSize: 8.4, weight: .bold)
        guard let symbol = NSImage(systemSymbolName: symbolName, accessibilityDescription: nil)?
            .withSymbolConfiguration(config) else {
            return
        }
        let drawSize = NSSize(width: radius * 1.85, height: radius * 1.85)
        let drawRect = NSRect(
            x: center.x - drawSize.width * 0.5,
            y: center.y - drawSize.height * 0.5,
            width: drawSize.width,
            height: drawSize.height
        )
        symbol.draw(in: drawRect, from: .zero, operation: .sourceOver, fraction: 1.0)
    }
}

/// Sculpted mini brand mark used inside the Klickr popover header.
struct KlickrBrandMark: View {
    var size: CGFloat = 28

    var body: some View {
        ZStack {
            RoundedRectangle(cornerRadius: size * 0.24, style: .continuous)
                .fill(
                    LinearGradient(
                        colors: [
                            Color(nsColor: NSColor(srgbRed: 0.19, green: 0.22, blue: 0.29, alpha: 1.0)),
                            Color(nsColor: NSColor(srgbRed: 0.08, green: 0.09, blue: 0.13, alpha: 1.0))
                        ],
                        startPoint: .top,
                        endPoint: .bottom
                    )
                )
                .overlay(
                    RoundedRectangle(cornerRadius: size * 0.24, style: .continuous)
                        .stroke(Color.white.opacity(0.18), lineWidth: 0.75)
                )
                .shadow(color: Color.black.opacity(0.22), radius: 2, y: 1)

            // Keycap dish
            RoundedRectangle(cornerRadius: size * 0.16, style: .continuous)
                .fill(
                    LinearGradient(
                        colors: [
                            Color(nsColor: NSColor(srgbRed: 0.30, green: 0.34, blue: 0.43, alpha: 1.0)),
                            Color(nsColor: NSColor(srgbRed: 0.18, green: 0.21, blue: 0.27, alpha: 1.0))
                        ],
                        startPoint: .top,
                        endPoint: .bottom
                    )
                )
                .frame(width: size * 0.64, height: size * 0.58)
                .offset(y: -size * 0.04)
                .overlay(
                    RoundedRectangle(cornerRadius: size * 0.16, style: .continuous)
                        .stroke(Color.white.opacity(0.22), lineWidth: 0.6)
                        .frame(width: size * 0.64, height: size * 0.58)
                        .offset(y: -size * 0.04)
                )

            // Mini waveform bars
            HStack(spacing: size * 0.045) {
                Capsule().fill(Color.cyan.opacity(0.95)).frame(width: size * 0.065, height: size * 0.14)
                Capsule().fill(Color.white.opacity(0.98)).frame(width: size * 0.065, height: size * 0.26)
                Capsule().fill(Color.orange.opacity(0.95)).frame(width: size * 0.065, height: size * 0.16)
            }
            .offset(y: -size * 0.04)

            // South-facing LED glow strip
            Capsule()
                .fill(
                    LinearGradient(
                        colors: [Color.cyan.opacity(0.85), Color.orange.opacity(0.8)],
                        startPoint: .leading,
                        endPoint: .trailing
                    )
                )
                .frame(width: size * 0.42, height: max(1.5, size * 0.055))
                .offset(y: size * 0.34)
        }
        .frame(width: size, height: size)
        .accessibilityHidden(true)
    }
}
