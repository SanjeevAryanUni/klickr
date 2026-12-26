import SwiftUI

public struct LiveTelemetryView: View {
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var lastTelemetry: KeystrokeTelemetry?
    @State private var pulseActive = false
    @State private var pulseGeneration = 0
    @State private var resetWorkItem: DispatchWorkItem?

    private let monitor = KeystrokeMonitor.shared

    public init() {}

    public var body: some View {
        HStack(spacing: 11) {
            // Tactile key icon circle
            ZStack {
                RoundedRectangle(cornerRadius: 9, style: .continuous)
                    .fill(tierColor.opacity(pulseActive ? (isRelease ? 0.16 : 0.28) : 0.10))
                    .frame(width: 36, height: 36)
                    .overlay(
                        RoundedRectangle(cornerRadius: 9, style: .continuous)
                            .stroke(tierColor.opacity(pulseActive ? 0.55 : 0.18), lineWidth: 0.9)
                    )
                    .scaleEffect(!reduceMotion && pulseActive ? (isRelease ? 1.03 : 1.08) : 1.0)
                    .animation(reduceMotion ? nil : .easeOut(duration: 0.12), value: pulseActive)

                Image(systemName: keyIcon)
                    .font(.system(size: 14, weight: .semibold))
                    .foregroundStyle(lastTelemetry == nil ? Color.secondary : tierColor)
            }

            // Key group, phase badge, tier badge, and source/g-force readout
            VStack(alignment: .leading, spacing: 3) {
                HStack(spacing: 5) {
                    Text(groupTitle)
                        .font(.system(size: 12, weight: .bold, design: .rounded))
                        .foregroundStyle(.primary)

                    if let phase = lastTelemetry?.phase {
                        Text(phase == .press ? "DOWN" : "UP")
                            .font(.system(size: 9.5, weight: .heavy, design: .monospaced))
                            .padding(.horizontal, 4)
                            .padding(.vertical, 1)
                            .background(
                                phase == .press ? tierColor.opacity(0.20) : Color.clear,
                                in: RoundedRectangle(cornerRadius: 3, style: .continuous)
                            )
                            .overlay(
                                RoundedRectangle(cornerRadius: 3, style: .continuous)
                                    .stroke(phase == .press ? tierColor.opacity(0.35) : Color.secondary.opacity(0.45), lineWidth: 0.7)
                            )
                            .foregroundStyle(phase == .press ? tierColor : .secondary)
                    }

                    if let tier = lastTelemetry?.velocityTier {
                        Text(tier.displayName.uppercased())
                            .font(.system(size: 9.5, weight: .heavy))
                            .padding(.horizontal, 4.5)
                            .padding(.vertical, 1)
                            .background(tierColor.opacity(0.16), in: Capsule())
                            .foregroundStyle(tierColor)
                    }
                }

                Text(subtitleText)
                    .font(.system(size: 9.5, design: lastTelemetry?.impactG != nil ? .monospaced : .default))
                    .foregroundStyle(.secondary)
                    .lineLimit(1)
                    .truncationMode(.tail)
            }

            Spacer(minLength: 4)

            // 4-tier stepped velocity meter (Soft / Medium / Hard / Slam)
            VStack(alignment: .trailing, spacing: 3) {
                HStack(alignment: .bottom, spacing: 3) {
                    ForEach(VelocityTier.allCases, id: \.self) { tier in
                        let active = tierIndex >= tier.index
                        RoundedRectangle(cornerRadius: 2, style: .continuous)
                            .fill(active ? color(for: tier) : Color.primary.opacity(0.10))
                            .frame(width: 6, height: barHeight(for: tier))
                            .opacity(active && isRelease ? 0.65 : 1.0)
                            .animation(reduceMotion ? nil : .easeOut(duration: 0.09), value: tierIndex)
                    }
                }
                .frame(height: 16, alignment: .bottom)

                Text(tierIndex > 0 ? "VELOCITY" : "IDLE")
                    .font(.system(size: 9.5, weight: .bold))
                    .tracking(0.4)
                    .foregroundStyle(.secondary.opacity(0.85))
            }
        }
        .padding(.horizontal, 10)
        .padding(.vertical, 9)
        .background(
            Color(nsColor: .controlBackgroundColor).opacity(0.68),
            in: RoundedRectangle(cornerRadius: 10, style: .continuous)
        )
        .overlay(
            RoundedRectangle(cornerRadius: 10, style: .continuous)
                .stroke(
                    pulseActive ? tierColor.opacity(0.38) : Color.primary.opacity(0.08),
                    lineWidth: pulseActive ? 1.0 : 0.75
                )
        )
        .onReceive(monitor.telemetrySubject) { telemetry in
            registerTelemetry(telemetry)
        }
        .onDisappear {
            resetWorkItem?.cancel()
            resetWorkItem = nil
            pulseActive = false
        }
        .accessibilityElement(children: .combine)
        .accessibilityLabel("Live typing telemetry")
        .accessibilityValue(accessibilitySummary)
    }

    private func registerTelemetry(_ telemetry: KeystrokeTelemetry) {
        resetWorkItem?.cancel()
        pulseGeneration &+= 1
        let currentGen = pulseGeneration

        lastTelemetry = telemetry
        pulseActive = true

        let work = DispatchWorkItem {
            guard pulseGeneration == currentGen else { return }
            pulseActive = false
        }
        resetWorkItem = work
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.14, execute: work)
    }

    private var isRelease: Bool {
        lastTelemetry?.phase == .release
    }

    private var tierIndex: Int {
        lastTelemetry?.velocityTier.index ?? 0
    }

    private var tierColor: Color {
        guard let tier = lastTelemetry?.velocityTier else { return .accentColor }
        return color(for: tier)
    }

    private func color(for tier: VelocityTier) -> Color {
        switch tier {
        case .soft: return .blue
        case .medium: return .green
        case .hard: return .orange
        case .slam: return .red
        }
    }

    private func barHeight(for tier: VelocityTier) -> CGFloat {
        switch tier {
        case .soft: return 7
        case .medium: return 10
        case .hard: return 13
        case .slam: return 16
        }
    }

    private var groupTitle: String {
        guard let group = lastTelemetry?.keyGroup else { return "Ready" }
        switch group {
        case .alpha: return "Alpha"
        case .space: return "Space"
        case .enter: return "Return"
        case .backspace: return "Delete"
        case .modifier: return "Modifier"
        case .navigation: return "Nav"
        }
    }

    private var keyIcon: String {
        guard let group = lastTelemetry?.keyGroup else { return "keyboard" }
        switch group {
        case .alpha: return "character.cursor.ibeam"
        case .space: return "space"
        case .enter: return "return"
        case .backspace: return "delete.left"
        case .modifier: return "command"
        case .navigation: return "arrow.up.and.down.and.arrow.left.and.right"
        }
    }

    private var subtitleText: String {
        guard let telemetry = lastTelemetry else {
            return "Type anywhere to hear switches"
        }
        if let g = telemetry.impactG, !telemetry.sourceDescription.contains("g)") {
            return String(format: "%.3fg · %@", g, telemetry.sourceDescription)
        }
        return telemetry.sourceDescription
    }

    private var accessibilitySummary: String {
        guard let telemetry = lastTelemetry else {
            return "Idle, waiting for typing"
        }
        let phaseLabel = telemetry.phase == .press ? "down" : "up"
        return "\(groupTitle) key \(phaseLabel), \(telemetry.velocityTier.displayName) velocity, \(telemetry.sourceDescription)"
    }
}
