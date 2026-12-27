import AppKit
import SwiftUI

public enum PopoverLayout {
    public static let width: CGFloat = 356
    public static let height: CGFloat = 588
}

public enum PopoverTab: String, CaseIterable, Identifiable {
    case play = "Play"
    case feel = "Feel"
    case rules = "Rules"

    public var id: String { rawValue }

    var symbolName: String {
        switch self {
        case .play: return "waveform"
        case .feel: return "slider.horizontal.3"
        case .rules: return "shield.lefthalf.filled"
        }
    }
}

public final class PopoverNavigationState: ObservableObject {
    @Published public var selectedTab: PopoverTab = .play

    public init(selectedTab: PopoverTab = .play) {
        self.selectedTab = selectedTab
    }
}

extension Color {
    /// Accessible amber/orange text with strong contrast in both light and dark appearances.
    static let klickrWarningText = Color(nsColor: NSColor(name: nil) { appearance in
        let isDark = appearance.bestMatch(from: [.darkAqua, .aqua]) == .darkAqua
        return isDark
            ? NSColor(srgbRed: 1.0, green: 0.70, blue: 0.25, alpha: 1.0)
            : NSColor(srgbRed: 0.72, green: 0.34, blue: 0.0, alpha: 1.0)
    })

    /// Accessible green text with strong contrast in both light and dark appearances.
    static let klickrSuccessText = Color(nsColor: NSColor(name: nil) { appearance in
        let isDark = appearance.bestMatch(from: [.darkAqua, .aqua]) == .darkAqua
        return isDark
            ? NSColor(srgbRed: 0.30, green: 0.85, blue: 0.39, alpha: 1.0)
            : NSColor(srgbRed: 0.07, green: 0.49, blue: 0.19, alpha: 1.0)
    })
}

public struct PopoverView: View {
    @ObservedObject private var settings = AppSettings.shared
    @ObservedObject private var monitor = KeystrokeMonitor.shared
    @ObservedObject private var packLibrary = PackLibrary.shared
    @ObservedObject private var soundEngine = SoundEngine.shared
    @ObservedObject private var globalHotkey = GlobalHotkey.shared
    @ObservedObject private var navigation: PopoverNavigationState

    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Namespace private var tabNamespace
    @State private var lastNonZeroVolume: Double = 0.80
    @State private var volumeZeroHint: String?
    @State private var hintWorkItem: DispatchWorkItem?
    @State private var releaseTestWorkItem: DispatchWorkItem?
    @State private var isTestingSound = false

    public init(navigation: PopoverNavigationState = PopoverNavigationState()) {
        self._navigation = ObservedObject(wrappedValue: navigation)
    }

    public var body: some View {
        VStack(spacing: 0) {
            // Fixed chrome: Header + Honest Status Pill + Segmented Tabs
            VStack(spacing: 10) {
                headerRow
                statusBanner
                segmentedTabBar
            }
            .padding(.horizontal, 14)
            .padding(.top, 13)
            .padding(.bottom, 10)

            Divider()
                .opacity(0.6)

            // Scrollable tab content so nothing clips in any state or OS font size.
            ScrollView(.vertical, showsIndicators: true) {
                Group {
                    switch navigation.selectedTab {
                    case .play:
                        playTabContent
                    case .feel:
                        FeelSettingsView()
                    case .rules:
                        RulesSettingsView()
                    }
                }
                .padding(.horizontal, 14)
                .padding(.vertical, 12)
            }
        }
        .frame(width: PopoverLayout.width, height: PopoverLayout.height)
        .background(Color(nsColor: .windowBackgroundColor))
        .onAppear {
            if settings.volume > 0.01 {
                lastNonZeroVolume = settings.volume
            }
        }
        .onDisappear {
            hintWorkItem?.cancel()
            hintWorkItem = nil
            releaseTestWorkItem?.cancel()
            releaseTestWorkItem = nil
            isTestingSound = false
        }
        .onChange(of: settings.volume) { newValue in
            if newValue > 0.01 {
                lastNonZeroVolume = newValue
                if volumeZeroHint != nil {
                    volumeZeroHint = nil
                }
            }
        }
    }

    // MARK: - Header

    private var headerRow: some View {
        HStack(spacing: 9) {
            KlickrBrandMark(size: 28)

            VStack(alignment: .leading, spacing: 1) {
                HStack(spacing: 5) {
                    Text("Klickr")
                        .font(.system(size: 14, weight: .bold))
                        .foregroundStyle(.primary)

                    Text("v\(shortVersionString)")
                        .font(.system(size: 9.5, weight: .semibold, design: .monospaced))
                        .padding(.horizontal, 4.5)
                        .padding(.vertical, 1)
                        .background(Color.secondary.opacity(0.14), in: Capsule())
                        .foregroundStyle(.secondary)
                }

                Text("Mechanical Keyboard Audio")
                    .font(.system(size: 9.5))
                    .foregroundStyle(.secondary)
            }

            Spacer()

            // Test Sound Button (press + realistic delayed release)
            Button {
                triggerTestSound()
            } label: {
                HStack(spacing: 4) {
                    Image(systemName: isTestingSound ? "speaker.wave.3.fill" : "speaker.wave.2.fill")
                        .font(.system(size: 10))
                    Text("Test")
                        .font(.system(size: 10.5, weight: .semibold))
                }
                .padding(.horizontal, 8.5)
                .padding(.vertical, 5)
                .background(
                    isTestingSound ? Color.accentColor.opacity(0.18) : Color.secondary.opacity(0.12),
                    in: RoundedRectangle(cornerRadius: 7, style: .continuous)
                )
                .foregroundStyle(isTestingSound ? Color.accentColor : Color.primary)
            }
            .buttonStyle(.plain)
            .help("Play a sample key press and release")
            .accessibilityLabel("Test sound")
            .accessibilityHint("Plays a sample press and release from the active sound pack")

            // Master Enable Toggle
            Toggle("", isOn: $settings.isEnabled)
                .toggleStyle(.switch)
                .controlSize(.small)
                .labelsHidden()
                .accessibilityLabel("Enable keyboard sounds")
                .accessibilityValue(settings.isEnabled ? "On" : "Muted")
                .help(settings.hotkeyEnabled ? "Toggle keyboard sounds (\(settings.hotkeyDisplayString))" : "Toggle keyboard sounds")
        }
    }

    // MARK: - Honest Live Status Pill / Permission Card

    @ViewBuilder
    private var statusBanner: some View {
        VStack(spacing: 6) {
            primaryStatusBanner

            if let loadError = soundEngine.latestLoadError, !loadError.isEmpty {
                statusPill(
                    color: .red,
                    symbol: "exclamationmark.triangle.fill",
                    symbolSize: 9.5,
                    text: loadError
                )
            }

            if settings.hotkeyEnabled,
               let hotkeyError = globalHotkey.registrationError,
               !hotkeyError.isEmpty {
                statusPill(
                    color: .orange,
                    symbol: "keyboard",
                    symbolSize: 9.5,
                    text: hotkeyError
                )
            }
        }
    }

    @ViewBuilder
    private var primaryStatusBanner: some View {
        let effectiveStatus: MonitorStatus = settings.isEnabled ? monitor.status : .disabled

        switch effectiveStatus {
        case .active:
            statusPill(
                color: .green,
                symbol: "circle.fill",
                symbolSize: 7,
                text: "Active — Listening for typing"
            )

        case .disabled:
            HStack(spacing: 6) {
                Image(systemName: "speaker.slash.fill")
                    .font(.system(size: 9.5, weight: .semibold))
                    .foregroundStyle(.secondary)
                Text(settings.hotkeyEnabled ? "Muted — \(settings.hotkeyDisplayString) to resume" : "Muted")
                    .font(.system(size: 10, weight: .medium))
                    .foregroundStyle(.secondary)
                Spacer()
                Button("Resume") {
                    settings.isEnabled = true
                }
                .buttonStyle(.bordered)
                .controlSize(.mini)
                .accessibilityLabel("Resume keyboard sounds")
            }
            .padding(.horizontal, 9)
            .padding(.vertical, 6)
            .background(Color.secondary.opacity(0.10), in: RoundedRectangle(cornerRadius: 8, style: .continuous))

        case .pausedSecureInput:
            statusPill(
                color: .blue,
                symbol: "lock.fill",
                symbolSize: 9.5,
                text: "Paused by Secure Input"
            )

        case .pausedMicActive:
            statusPill(
                color: .orange,
                symbol: "mic.slash.fill",
                symbolSize: 9.5,
                text: "Auto-Muted — Mic Active"
            )

        case .pausedExcludedApp(let appName):
            statusPill(
                color: .orange,
                symbol: "pause.circle.fill",
                symbolSize: 9.5,
                text: "Muted in \(appName)"
            )

        case .permissionRequired(let accessibility, let inputMonitoring):
            permissionCard(accessibilityGranted: accessibility, inputMonitoringGranted: inputMonitoring)

        case .error(let message):
            statusPill(
                color: .red,
                symbol: "exclamationmark.triangle.fill",
                symbolSize: 9.5,
                text: message
            )
        }
    }

    private func statusPill(color: Color, symbol: String, symbolSize: CGFloat, text: String) -> some View {
        let textColor: Color = {
            if color == .green { return Color.primary.opacity(0.88) }
            if color == .orange { return Color.klickrWarningText }
            return color
        }()
        return HStack(spacing: 6) {
            Image(systemName: symbol)
                .font(.system(size: symbolSize, weight: .semibold))
                .foregroundStyle(color == .orange ? Color.klickrWarningText : color)

            Text(text)
                .font(.system(size: 10, weight: .medium))
                .foregroundStyle(textColor)
                .lineLimit(1)
                .truncationMode(.tail)

            Spacer()
        }
        .padding(.horizontal, 9)
        .padding(.vertical, 6)
        .background(color.opacity(0.10), in: RoundedRectangle(cornerRadius: 8, style: .continuous))
        .overlay(
            RoundedRectangle(cornerRadius: 8, style: .continuous)
                .stroke(color.opacity(0.24), lineWidth: 0.75)
        )
        .help(text)
    }

    private func permissionCard(accessibilityGranted: Bool, inputMonitoringGranted: Bool) -> some View {
        let needsRestart = KeystrokeMonitor.needsRestartForPermissions(
            accessibility: accessibilityGranted,
            inputMonitoring: inputMonitoringGranted,
            hasActiveTap: monitor.hasActiveTap
        )
        return VStack(alignment: .leading, spacing: 7) {
            HStack(spacing: 6) {
                Image(systemName: needsRestart ? "arrow.clockwise.circle.fill" : "exclamationmark.triangle.fill")
                    .font(.system(size: 11))
                    .foregroundStyle(Color.klickrWarningText)
                Text(needsRestart ? "Restart Required to Finish Setup" : "Set up typing sounds")
                    .font(.system(size: 10.5, weight: .bold))
                    .foregroundStyle(Color.klickrWarningText)
                Spacer()
                Button {
                    KeystrokeMonitor.shared.refreshPermissionsAndStatus()
                } label: {
                    Label("Refresh", systemImage: "arrow.clockwise")
                        .font(.system(size: 10, weight: .semibold))
                        .foregroundStyle(.secondary)
                }
                .buttonStyle(.plain)
                .help("Re-check macOS permissions")
                .accessibilityLabel("Re-check permissions")
            }

            if !needsRestart {
                Text("Try Test above without keyboard access. For sound in other apps, enable Input Monitoring for Klickr. Key presses are processed on this Mac. Typed text is never logged.")
                    .font(.system(size: 11))
                    .fixedSize(horizontal: false, vertical: true)
                permissionRow(
                    title: "Input Monitoring",
                    granted: inputMonitoringGranted,
                    actionTitle: "Open Settings",
                    action: { KeystrokeMonitor.requestInputMonitoringPermission() }
                )
                if inputMonitoringGranted && !accessibilityGranted {
                    Text("Still silent? Quit and reopen first. If the listener still cannot start, Accessibility can allow the fallback listener.")
                        .font(.system(size: 11))
                        .fixedSize(horizontal: false, vertical: true)
                    Button("Quit & Reopen Klickr") { AppDelegate.relaunchApp() }
                        .controlSize(.small)
                    permissionRow(
                        title: "Accessibility",
                        granted: false,
                        actionTitle: "Open Settings",
                        action: { KeystrokeMonitor.requestAccessibilityPermission() },
                        optional: true
                    )
                } else {
                    Text("Return to the menu bar icon and click Refresh after enabling access.")
                        .font(.system(size: 10.5))
                        .fixedSize(horizontal: false, vertical: true)
                }
            }

            if needsRestart {
                VStack(alignment: .leading, spacing: 5) {
                    Text("macOS has granted both permissions. Quit and reopen Klickr to attach global keystroke listening.")
                        .font(.system(size: 9.5))
                        .foregroundStyle(.secondary)
                        .fixedSize(horizontal: false, vertical: true)

                    Button {
                        AppDelegate.relaunchApp()
                    } label: {
                        HStack(spacing: 4) {
                            Image(systemName: "arrow.clockwise")
                                .font(.system(size: 9.5, weight: .semibold))
                            Text("Quit & Reopen Klickr")
                                .font(.system(size: 10, weight: .semibold))
                        }
                        .frame(maxWidth: .infinity)
                    }
                    .buttonStyle(.borderedProminent)
                    .controlSize(.small)
                    .tint(.orange)
                    .accessibilityLabel("Quit and reopen Klickr to activate permissions")
                }
                .padding(.top, 2)
            }
        }
        .padding(9)
        .background(Color.orange.opacity(0.10), in: RoundedRectangle(cornerRadius: 9, style: .continuous))
        .overlay(
            RoundedRectangle(cornerRadius: 9, style: .continuous)
                .stroke(Color.orange.opacity(0.32), lineWidth: 0.75)
        )
    }

    private func permissionRow(title: String, granted: Bool, actionTitle: String, action: @escaping () -> Void, optional: Bool = false) -> some View {
        HStack(spacing: 6) {
            Image(systemName: granted ? "checkmark.circle.fill" : "exclamationmark.circle.fill")
                .font(.system(size: 10.5))
                .foregroundStyle(granted ? Color.klickrSuccessText : Color.klickrWarningText)

            Text(title)
                .font(.system(size: 10, weight: .medium))
                .foregroundStyle(.primary)

            Text(granted ? "Granted" : (optional ? "Optional" : "Required"))
                .font(.system(size: 9.5, weight: .semibold))
                .foregroundStyle(granted ? Color.klickrSuccessText : Color.klickrWarningText)

            Spacer()

            if !granted {
                Button(actionTitle, action: action)
                    .buttonStyle(.borderedProminent)
                    .controlSize(.mini)
                    .tint(.orange)
                    .accessibilityLabel("Request and open \(title) settings")
            }
        }
    }

    // MARK: - Segmented Tab Bar

    private var segmentedTabBar: some View {
        HStack(spacing: 3) {
            ForEach(PopoverTab.allCases) { tab in
                let isSelected = navigation.selectedTab == tab
                Button {
                    if reduceMotion {
                        navigation.selectedTab = tab
                    } else {
                        withAnimation(.spring(response: 0.24, dampingFraction: 0.82)) {
                            navigation.selectedTab = tab
                        }
                    }
                } label: {
                    HStack(spacing: 4) {
                        Image(systemName: tab.symbolName)
                            .font(.system(size: 9.5, weight: .semibold))
                        Text(tab.rawValue)
                            .font(.system(size: 11, weight: isSelected ? .semibold : .medium))
                    }
                    .frame(maxWidth: .infinity)
                    .padding(.vertical, 5.5)
                    .background {
                        if isSelected {
                            RoundedRectangle(cornerRadius: 7, style: .continuous)
                                .fill(Color(nsColor: .controlBackgroundColor))
                                .shadow(color: Color.black.opacity(0.10), radius: 1.5, y: 1)
                                .matchedGeometryEffect(id: "activeTab", in: tabNamespace)
                        }
                    }
                    .foregroundStyle(isSelected ? Color.primary : Color.secondary)
                }
                .buttonStyle(.plain)
                .accessibilityLabel("\(tab.rawValue) tab")
                .accessibilityAddTraits(isSelected ? .isSelected : [])
            }
        }
        .padding(3)
        .background(Color.primary.opacity(0.06), in: RoundedRectangle(cornerRadius: 9, style: .continuous))
        .accessibilityElement(children: .contain)
    }

    // MARK: - Tab 1: Play

    private var playTabContent: some View {
        VStack(alignment: .leading, spacing: 11) {
            LiveTelemetryView()

            volumeAndToneCard

            SoundPackPicker(
                packs: packLibrary.packs,
                selectedPackId: $settings.selectedPackId,
                onSelect: { selected in
                    SoundEngine.shared.loadPack(selected)
                },
                onVolumeZeroPreview: {
                    showVolumeZeroHint()
                }
            )
        }
    }

    private var volumeAndToneCard: some View {
        VStack(spacing: 9) {
            // Master Volume
            VStack(spacing: 3) {
                HStack(spacing: 6) {
                    Button {
                        toggleVolumeMute()
                    } label: {
                        Image(systemName: volumeSymbolName)
                            .font(.system(size: 11))
                            .foregroundStyle(settings.volume <= 0.001 ? Color.klickrWarningText : .secondary)
                            .frame(width: 16)
                    }
                    .buttonStyle(.plain)
                    .help(settings.volume <= 0.001 ? "Restore volume" : "Mute volume to 0%")
                    .accessibilityLabel(settings.volume <= 0.001 ? "Unmute master volume" : "Mute master volume")

                    Text("MASTER VOLUME")
                        .font(.system(size: 9.5, weight: .bold))
                        .tracking(0.6)
                        .foregroundStyle(.secondary)

                    Spacer()

                    Text(volumeDisplayLabel)
                        .font(.system(size: 10, weight: .semibold, design: .monospaced))
                        .foregroundStyle(settings.volume <= 0.001 ? Color.klickrWarningText : .secondary)
                }

                Slider(value: $settings.volume, in: 0.0...1.0)
                    .controlSize(.small)
                    .accessibilityLabel("Master volume")
                    .accessibilityValue(volumeAccessibilityValue)
            }

            Divider()
                .opacity(0.65)

            // Quick Acoustic Shaping Strip
            VStack(spacing: 7) {
                HStack(spacing: 6) {
                    Text("Thock")
                        .font(.system(size: 9.5, weight: settings.toneBalance < -0.15 ? .semibold : .medium))
                        .foregroundStyle(settings.toneBalance < -0.15 ? Color.primary : Color.secondary)

                    Slider(value: $settings.toneBalance, in: -1.0...1.0)
                        .controlSize(.small)
                        .accessibilityLabel("Tone balance")
                        .accessibilityValue(toneDescription)
                        .onChange(of: settings.toneBalance) { _ in
                            SoundEngine.shared.applyMixSettings(settings.snapshot())
                        }

                    Text("Clack")
                        .font(.system(size: 9.5, weight: settings.toneBalance > 0.15 ? .semibold : .medium))
                        .foregroundStyle(settings.toneBalance > 0.15 ? Color.primary : Color.secondary)

                    if abs(settings.toneBalance) > 0.04 {
                        Button {
                            settings.toneBalance = 0.0
                            SoundEngine.shared.applyMixSettings(settings.snapshot())
                        } label: {
                            Image(systemName: "arrow.counterclockwise")
                                .font(.system(size: 9.5, weight: .semibold))
                                .foregroundStyle(.secondary)
                        }
                        .buttonStyle(.plain)
                        .help("Center tone balance")
                        .accessibilityLabel("Reset tone balance to neutral")
                    }
                }

                HStack(spacing: 8) {
                    Toggle("Upstroke", isOn: $settings.releaseEnabled)
                        .font(.system(size: 10, weight: .medium))
                        .toggleStyle(.switch)
                        .controlSize(.mini)
                        .fixedSize()
                        .accessibilityLabel("Upstroke release sounds")
                        .accessibilityValue(settings.releaseEnabled ? "Enabled" : "Disabled")

                    Slider(value: $settings.releaseVolume, in: 0.0...1.0)
                        .controlSize(.small)
                        .disabled(!settings.releaseEnabled)
                        .opacity(settings.releaseEnabled ? 1.0 : 0.4)
                        .accessibilityLabel("Upstroke release volume")
                        .accessibilityValue("\(Int((settings.releaseVolume * 100).rounded())) percent")

                    Text("\(Int((settings.releaseVolume * 100).rounded()))%")
                        .font(.system(size: 9.5, weight: .semibold, design: .monospaced))
                        .foregroundStyle(.secondary)
                        .frame(width: 34, alignment: .trailing)
                        .opacity(settings.releaseEnabled ? 1.0 : 0.4)
                }
            }

            if let hint = volumeZeroHint {
                HStack(spacing: 4) {
                    Image(systemName: "speaker.slash")
                        .font(.system(size: 9.5))
                    Text("\(hint) — raise Master Volume to hear playback.")
                        .font(.system(size: 9.5, weight: .medium))
                }
                .foregroundStyle(Color.klickrWarningText)
                .frame(maxWidth: .infinity, alignment: .leading)
            }
        }
        .padding(10)
        .background(
            Color(nsColor: .controlBackgroundColor).opacity(0.62),
            in: RoundedRectangle(cornerRadius: 10, style: .continuous)
        )
        .overlay(
            RoundedRectangle(cornerRadius: 10, style: .continuous)
                .stroke(Color.primary.opacity(0.08), lineWidth: 0.75)
        )
    }

    // MARK: - Actions & Helpers

    private func triggerTestSound() {
        releaseTestWorkItem?.cancel()

        if settings.volume <= 0.001 {
            showVolumeZeroHint()
            return
        }

        isTestingSound = true
        SoundEngine.shared.testSound(group: .alpha, phase: .press)

        let releaseWork = DispatchWorkItem {
            if settings.releaseEnabled {
                SoundEngine.shared.testSound(group: .alpha, phase: .release)
            }
            isTestingSound = false
        }
        releaseTestWorkItem = releaseWork
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.09, execute: releaseWork)
    }

    private func showVolumeZeroHint() {
        hintWorkItem?.cancel()
        volumeZeroHint = "Volume is 0%"
        AccessibilityAnnouncer.announce("Volume is 0 percent. Raise Master Volume to hear playback.")
        let work = DispatchWorkItem {
            volumeZeroHint = nil
        }
        hintWorkItem = work
        DispatchQueue.main.asyncAfter(deadline: .now() + 2.2, execute: work)
    }

    private func toggleVolumeMute() {
        if settings.volume <= 0.001 {
            settings.volume = max(0.25, lastNonZeroVolume)
        } else {
            lastNonZeroVolume = settings.volume
            settings.volume = 0.0
        }
    }

    private var volumeDisplayLabel: String {
        if settings.volume <= 0.001 { return "Muted" }
        let percent = Int((settings.volume * 100).rounded())
        return percent == 0 ? "<1%" : "\(percent)%"
    }

    private var volumeAccessibilityValue: String {
        if settings.volume <= 0.001 { return "Muted" }
        let percent = Int((settings.volume * 100).rounded())
        return percent == 0 ? "Less than 1 percent" : "\(percent) percent"
    }

    private var volumeSymbolName: String {
        if settings.volume <= 0.001 { return "speaker.slash.fill" }
        if settings.volume < 0.35 { return "speaker.wave.1.fill" }
        if settings.volume < 0.72 { return "speaker.wave.2.fill" }
        return "speaker.wave.3.fill"
    }

    private var toneDescription: String {
        if settings.toneBalance < -0.15 { return "Warmer thock" }
        if settings.toneBalance > 0.15 { return "Brighter clack" }
        return "Neutral"
    }

    private var shortVersionString: String {
        Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String ?? "2.4.0"
    }
}
