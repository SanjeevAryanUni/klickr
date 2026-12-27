import SwiftUI

public struct FeelSettingsView: View {
    @ObservedObject private var settings = AppSettings.shared
    @ObservedObject private var accelerometer = AccelerometerReader.shared
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    @State private var recalibratedFlash = false
    @State private var flashWorkItem: DispatchWorkItem?

    public init() {}

    public var body: some View {
        VStack(alignment: .leading, spacing: 11) {
            velocityModeSection
            sensorStatusCard
            calibrationCard
            dynamicsCard
            keyBehaviorCard
        }
        .onDisappear {
            flashWorkItem?.cancel()
            flashWorkItem = nil
            recalibratedFlash = false
        }
    }

    // MARK: - Velocity Mode

    private var velocityModeSection: some View {
        SettingsCard(title: "VELOCITY DETECTION") {
            VStack(alignment: .leading, spacing: 7) {
                Picker("Velocity Mode", selection: $settings.velocityMode) {
                    ForEach(VelocityMode.allCases, id: \.self) { mode in
                        Text(mode.displayName).tag(mode)
                    }
                }
                .labelsHidden()
                .pickerStyle(.menu)
                .frame(maxWidth: .infinity, alignment: .leading)
                .accessibilityLabel("Velocity detection mode")

                Text(modeDescription)
                    .font(.system(size: 10))
                    .foregroundStyle(.secondary)
                    .fixedSize(horizontal: false, vertical: true)
            }
        }
    }

    private var modeDescription: String {
        switch settings.velocityMode {
        case .accelerometer:
            return "Measures real chassis impact force from Apple Silicon’s motion sensor (falls back smoothly if unavailable)."
        case .cadence:
            return "Estimates strike force from typing rhythm, speed, and key mass on any Mac."
        case .fixed:
            return "Plays every keystroke at a consistent medium strike velocity."
        }
    }

    // MARK: - Honest Sensor Status Card

    private var sensorStatusCard: some View {
        SettingsCard(title: settings.velocityMode == .accelerometer ? "ACCELEROMETER STATUS" : "VELOCITY STATUS") {
            VStack(alignment: .leading, spacing: 8) {
                HStack(spacing: 8) {
                    Circle()
                        .fill(sensorStatusColor)
                        .frame(width: 8, height: 8)

                    VStack(alignment: .leading, spacing: 1) {
                        Text(sensorStatusTitle)
                            .font(.system(size: 11, weight: .semibold))
                            .foregroundStyle(.primary)

                        Text(sensorStatusDetail)
                            .font(.system(size: 9.5))
                            .foregroundStyle(.secondary)
                            .fixedSize(horizontal: false, vertical: true)
                    }

                    Spacer()

                    if case .active = accelerometer.status {
                        Text(String(format: "%.3fg", accelerometer.latestDeltaG))
                            .font(.system(size: 10.5, weight: .semibold, design: .monospaced))
                            .foregroundStyle(liveMeterColor)
                    }
                }

                if case .active = accelerometer.status {
                    liveForceMeter
                }
            }
        }
    }

    private func effectiveThresholdsG() -> (soft: Double, medium: Double, hard: Double) {
        let sens = settings.sensitivity.isFinite ? min(2.0, max(0.4, settings.sensitivity)) : 1.0
        let rawSoft = max(0.002, settings.softThresholdG.isFinite ? settings.softThresholdG : AppSettings.defaultSoftThresholdG)
        let rawMed = max(rawSoft + 0.002, settings.mediumThresholdG.isFinite ? settings.mediumThresholdG : AppSettings.defaultMediumThresholdG)
        let rawHard = max(rawMed + 0.002, settings.hardThresholdG.isFinite ? settings.hardThresholdG : AppSettings.defaultHardThresholdG)
        return (rawSoft / sens, rawMed / sens, rawHard / sens)
    }

    private var liveForceMeter: some View {
        let thresholds = effectiveThresholdsG()
        let safeSoft = thresholds.soft
        let safeMed = thresholds.medium
        let safeHard = thresholds.hard
        let safeDelta = accelerometer.latestDeltaG.isFinite ? max(0.0, accelerometer.latestDeltaG) : 0.0
        let maxG = max(0.10, safeHard * 1.65)
        let fraction = maxG > 0 ? min(1.0, max(0.0, safeDelta / maxG)) : 0.0
        let softPos = maxG > 0 ? min(0.95, max(0.02, safeSoft / maxG)) : 0.02
        let medPos = maxG > 0 ? min(0.96, max(softPos + 0.02, safeMed / maxG)) : 0.25
        let hardPos = maxG > 0 ? min(0.98, max(medPos + 0.02, safeHard / maxG)) : 0.6

        return VStack(spacing: 3) {
            GeometryReader { geo in
                let w = max(0, geo.size.width)
                ZStack(alignment: .leading) {
                    RoundedRectangle(cornerRadius: 4, style: .continuous)
                        .fill(Color.primary.opacity(0.08))

                    RoundedRectangle(cornerRadius: 4, style: .continuous)
                        .fill(liveMeterColor)
                        .frame(width: (w > 0 && fraction > 0.001) ? w * fraction : 0)
                        .animation(reduceMotion ? nil : .easeOut(duration: 0.08), value: fraction)

                    // Threshold tick marks
                    thresholdTick(x: min(max(0, w - 1.5), w * softPos), color: .blue)
                    thresholdTick(x: min(max(0, w - 1.5), w * medPos), color: Color.klickrSuccessText)
                    thresholdTick(x: min(max(0, w - 1.5), w * hardPos), color: Color.klickrWarningText)
                }
            }
            .frame(height: 8)
            .accessibilityLabel("Live impact force meter")
            .accessibilityValue(String(format: "%.3f g", safeDelta))

            GeometryReader { geo in
                let w = max(0, geo.size.width)
                let labelXs = Self.alignedThresholdLabelXPositions(
                    width: w,
                    softPos: softPos,
                    medPos: medPos,
                    hardPos: hardPos
                )
                ZStack(alignment: .leading) {
                    Text("0g")
                        .frame(maxWidth: .infinity, alignment: .leading)

                    Text("S")
                        .foregroundStyle(.blue)
                        .position(x: labelXs.soft, y: 6.5)
                        .help("Soft threshold: \(formatG(safeSoft))")

                    Text("M")
                        .foregroundStyle(Color.klickrSuccessText)
                        .position(x: labelXs.medium, y: 6.5)
                        .help("Medium threshold: \(formatG(safeMed))")

                    Text("H")
                        .foregroundStyle(Color.klickrWarningText)
                        .position(x: labelXs.hard, y: 6.5)
                        .help("Hard threshold: \(formatG(safeHard))")

                    Text(formatG(maxG))
                        .frame(maxWidth: .infinity, alignment: .trailing)
                }
            }
            .frame(height: 13)
            .font(.system(size: 9.5, weight: .semibold, design: .monospaced))
            .foregroundStyle(.secondary)
        }
    }

    static func alignedThresholdLabelXPositions(
        width: CGFloat,
        softPos: Double,
        medPos: Double,
        hardPos: Double,
        minEdgePadding: CGFloat = 24,
        trailingPadding: CGFloat = 38,
        minSpacing: CGFloat = 14
    ) -> (soft: CGFloat, medium: CGFloat, hard: CGFloat) {
        let low = min(width * 0.5, minEdgePadding)
        let high = max(low, width - trailingPadding)
        var s = min(max(width * CGFloat(softPos), low), high)
        var m = min(max(width * CGFloat(medPos), low), high)
        var h = min(max(width * CGFloat(hardPos), low), high)

        if m < s + minSpacing {
            m = min(high, s + minSpacing)
        }
        if h < m + minSpacing {
            h = min(high, m + minSpacing)
        }
        // Pull left if hard hit the trailing boundary.
        if h - m < minSpacing {
            m = max(low, h - minSpacing)
        }
        if m - s < minSpacing {
            s = max(low, m - minSpacing)
        }
        return (s, m, h)
    }

    private func thresholdTick(x: CGFloat, color: Color) -> some View {
        Rectangle()
            .fill(color.opacity(0.9))
            .frame(width: 1.5, height: 10)
            .offset(x: x)
    }

    private var sensorStatusColor: Color {
        switch accelerometer.status {
        case .active: return .green
        case .initializing: return .blue
        case .unavailable(let reason) where reason.hasPrefix("Standby") || reason.hasPrefix("Paused"):
            return .secondary
        case .unavailable: return .orange
        case .permissionDenied: return .red
        }
    }

    private var sensorStatusTitle: String {
        switch accelerometer.status {
        case .active(let hz):
            return "Hardware Sensor Active (\(hz) Hz)"
        case .initializing:
            return "Initializing Accelerometer…"
        case .unavailable(let reason) where reason.hasPrefix("Standby"):
            return "Sensor in Standby"
        case .unavailable(let reason) where reason.hasPrefix("Paused"):
            return "Sensor Paused"
        case .unavailable:
            return "Hardware Sensor Unavailable"
        case .permissionDenied:
            return "Sensor Access Denied"
        }
    }

    private var sensorStatusDetail: String {
        switch accelerometer.status {
        case .active:
            return "Live Apple Silicon chassis motion sensing is running."
        case .initializing:
            return "Probing Apple Silicon SPU accelerometer interface."
        case .unavailable(let reason):
            return "\(reason) Adaptive Cadence works on all Macs."
        case .permissionDenied:
            return "Grant access or switch to Adaptive Cadence mode."
        }
    }

    private var liveMeterColor: Color {
        let g = accelerometer.latestDeltaG.isFinite ? max(0.0, accelerometer.latestDeltaG) : 0.0
        let thresholds = effectiveThresholdsG()
        if g >= thresholds.hard { return .red }
        if g >= thresholds.medium { return .orange }
        if g >= thresholds.soft { return .green }
        return .blue
    }

    // MARK: - Interactive Force Calibration

    private var calibrationCard: some View {
        let isAccelMode = settings.velocityMode == .accelerometer
        return SettingsCard(
            title: "FORCE CALIBRATION",
            trailing: isAccelMode ? nil : "Accelerometer only"
        ) {
            VStack(alignment: .leading, spacing: 8) {
                thresholdSlider(
                    label: "Soft → Medium",
                    value: Binding(
                        get: { settings.softThresholdG },
                        set: { newVal in
                            settings.softThresholdG = min(newVal, max(0.004, settings.mediumThresholdG - 0.004))
                        }
                    ),
                    range: 0.004...0.045,
                    tint: .blue
                )

                thresholdSlider(
                    label: "Medium → Hard",
                    value: Binding(
                        get: { settings.mediumThresholdG },
                        set: { newVal in
                            let clampedLow = settings.softThresholdG + 0.004
                            let clampedHigh = max(clampedLow, settings.hardThresholdG - 0.005)
                            settings.mediumThresholdG = min(max(newVal, clampedLow), clampedHigh)
                        }
                    ),
                    range: 0.010...0.085,
                    tint: .green
                )

                thresholdSlider(
                    label: "Hard → Slam",
                    value: Binding(
                        get: { settings.hardThresholdG },
                        set: { newVal in
                            settings.hardThresholdG = max(newVal, settings.mediumThresholdG + 0.005)
                        }
                    ),
                    range: 0.025...0.140,
                    tint: .orange
                )

                HStack(spacing: 8) {
                    Button {
                        accelerometer.recalibrateBaseline()
                        triggerRecalibrateFlash()
                    } label: {
                        HStack(spacing: 4) {
                            Image(systemName: recalibratedFlash ? "checkmark" : "scope")
                                .font(.system(size: 10, weight: .semibold))
                            Text(recalibratedFlash ? "Recalibrated" : "Recalibrate Baseline")
                                .font(.system(size: 10.5, weight: .medium))
                        }
                        .frame(maxWidth: .infinity)
                    }
                    .buttonStyle(.bordered)
                    .controlSize(.small)
                    .disabled(!accelerometer.isHardwareSensorActive)
                    .accessibilityLabel("Recalibrate accelerometer gravity baseline")

                    Button("Reset Defaults") {
                        settings.resetCalibration()
                    }
                    .buttonStyle(.bordered)
                    .controlSize(.small)
                    .accessibilityLabel("Reset force calibration thresholds to defaults")
                }
                .padding(.top, 2)
            }
            .disabled(!isAccelMode)
            .opacity(isAccelMode ? 1.0 : 0.65)
        }
    }

    private func thresholdSlider(
        label: String,
        value: Binding<Double>,
        range: ClosedRange<Double>,
        tint: Color
    ) -> some View {
        VStack(spacing: 2) {
            HStack {
                Text(label)
                    .font(.system(size: 10.5))
                Spacer()
                Text(formatG(value.wrappedValue))
                    .font(.system(size: 10, weight: .semibold, design: .monospaced))
                    .foregroundStyle(.secondary)
            }
            Slider(value: value, in: range)
                .tint(tint)
                .controlSize(.small)
                .accessibilityLabel(label)
                .accessibilityValue(formatG(value.wrappedValue))
        }
    }

    // MARK: - Dynamics & Spatial Acoustics

    private var dynamicsCard: some View {
        SettingsCard(title: "DYNAMICS & SPACE") {
            VStack(alignment: .leading, spacing: 9) {
                // Sensitivity
                VStack(spacing: 2) {
                    HStack {
                        Text("Impact Sensitivity")
                            .font(.system(size: 11))
                        Spacer()
                        Text(String(format: "%.2f×", settings.sensitivity))
                            .font(.system(size: 10, weight: .semibold, design: .monospaced))
                            .foregroundStyle(.secondary)
                    }
                    Slider(value: $settings.sensitivity, in: 0.4...2.0)
                        .controlSize(.small)
                        .disabled(settings.velocityMode == .fixed)
                        .accessibilityLabel("Impact sensitivity")
                        .accessibilityValue(String(format: "%.2f times", settings.sensitivity))
                }
                .opacity(settings.velocityMode == .fixed ? 0.5 : 1.0)

                Divider()

                // Spatial Stereo
                VStack(alignment: .leading, spacing: 5) {
                    Toggle("Spatial Stereo Keyboard", isOn: $settings.spatialAudio)
                        .font(.system(size: 11))
                        .toggleStyle(.switch)
                        .controlSize(.mini)

                    if settings.spatialAudio {
                        HStack {
                            Text("Stereo Width")
                                .font(.system(size: 10.5))
                                .foregroundStyle(.secondary)
                            Slider(value: $settings.spatialWidth, in: 0.0...1.0)
                                .controlSize(.small)
                                .accessibilityLabel("Stereo width")
                                .accessibilityValue("\(Int((settings.spatialWidth * 100).rounded())) percent")
                            Text("\(Int((settings.spatialWidth * 100).rounded()))%")
                                .font(.system(size: 9.5, weight: .semibold, design: .monospaced))
                                .foregroundStyle(.secondary)
                                .frame(width: 34, alignment: .trailing)
                        }
                    }
                }

                Divider()

                // Pitch variation
                Toggle("Natural Pitch Variation (±1.5%)", isOn: $settings.pitchVariation)
                    .font(.system(size: 11))
                    .toggleStyle(.switch)
                    .controlSize(.mini)

                // Room Reverb
                VStack(spacing: 2) {
                    HStack {
                        Text("Subtle Room Reverb")
                            .font(.system(size: 11))
                        Spacer()
                        Text("\(Int((settings.reverbMix * 100).rounded()))%")
                            .font(.system(size: 10, weight: .semibold, design: .monospaced))
                            .foregroundStyle(.secondary)
                    }
                    Slider(value: $settings.reverbMix, in: 0.0...0.25)
                        .controlSize(.small)
                        .accessibilityLabel("Subtle room reverb")
                        .accessibilityValue("\(Int((settings.reverbMix * 100).rounded())) percent")
                }
            }
            .onChange(of: settings.reverbMix) { _ in
                SoundEngine.shared.applyMixSettings(settings.snapshot())
            }
        }
    }

    // MARK: - Key Behavior

    private var keyBehaviorCard: some View {
        SettingsCard(title: "KEY BEHAVIOR") {
            VStack(alignment: .leading, spacing: 8) {
                Toggle("Play Upstroke Release Sounds", isOn: $settings.releaseEnabled)
                    .font(.system(size: 11))
                    .toggleStyle(.switch)
                    .controlSize(.mini)

                if settings.releaseEnabled {
                    HStack {
                        Text("Release Volume")
                            .font(.system(size: 10.5))
                            .foregroundStyle(.secondary)
                        Slider(value: $settings.releaseVolume, in: 0.0...1.0)
                            .controlSize(.small)
                            .accessibilityLabel("Upstroke release volume")
                            .accessibilityValue("\(Int((settings.releaseVolume * 100).rounded())) percent")
                        Text("\(Int((settings.releaseVolume * 100).rounded()))%")
                            .font(.system(size: 9.5, weight: .semibold, design: .monospaced))
                            .foregroundStyle(.secondary)
                            .frame(width: 34, alignment: .trailing)
                    }
                }

                Divider()

                Toggle("Play Modifier Keys (⌘ ⇧ ⌥ ⌃)", isOn: $settings.playModifierKeys)
                    .font(.system(size: 11))
                    .toggleStyle(.switch)
                    .controlSize(.mini)

                Toggle("Play Held-Key Repeat", isOn: $settings.playKeyRepeat)
                    .font(.system(size: 11))
                    .toggleStyle(.switch)
                    .controlSize(.mini)
            }
        }
    }

    // MARK: - Helpers

    private func formatG(_ value: Double) -> String {
        String(format: "%.3fg", value)
    }

    private func triggerRecalibrateFlash() {
        flashWorkItem?.cancel()
        recalibratedFlash = true
        let work = DispatchWorkItem {
            recalibratedFlash = false
        }
        flashWorkItem = work
        DispatchQueue.main.asyncAfter(deadline: .now() + 1.4, execute: work)
    }
}

/// Reusable quiet macOS card container with uppercase eyebrow label.
struct SettingsCard<Content: View>: View {
    let title: String
    var trailing: String?
    @ViewBuilder let content: () -> Content

    var body: some View {
        VStack(alignment: .leading, spacing: 7) {
            HStack {
                Text(title)
                    .font(.system(size: 9.5, weight: .bold))
                    .tracking(0.6)
                    .foregroundStyle(.secondary)
                Spacer()
                if let trailing {
                    Text(trailing)
                        .font(.system(size: 9.5, weight: .medium))
                        .foregroundStyle(.secondary)
                }
            }
            .padding(.horizontal, 2)

            content()
                .padding(10)
                .frame(maxWidth: .infinity, alignment: .leading)
                .background(
                    Color(nsColor: .controlBackgroundColor).opacity(0.62),
                    in: RoundedRectangle(cornerRadius: 10, style: .continuous)
                )
                .overlay(
                    RoundedRectangle(cornerRadius: 10, style: .continuous)
                        .stroke(Color.primary.opacity(0.08), lineWidth: 0.75)
                )
        }
    }
}
