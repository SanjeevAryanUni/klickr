import AppKit
import ServiceManagement
import SwiftUI
import UniformTypeIdentifiers

public enum ShortcutCaptureDecision: Equatable, Sendable {
    case cancel
    case ignoreModifierOnly
    case rejectMissingModifier
    case accept(keyCode: UInt32, modifiers: UInt32)
}

public struct RulesSettingsView: View {
    @ObservedObject private var settings = AppSettings.shared
    @ObservedObject private var micMonitor = AudioActivityMonitor.shared
    @ObservedObject private var packLibrary = PackLibrary.shared
    @ObservedObject private var globalHotkey = GlobalHotkey.shared

    @State private var showingCreditsSheet = false
    @State private var showingResetConfirmation = false
    @State private var launchAtLoginNotice: String?
    @State private var isRecordingHotkey = false
    @State private var hotkeyMonitor: Any?
    @State private var recordingHint: String?

    public init() {}

    public static func evaluateShortcutKeyEvent(
        keyCode: UInt16,
        modifierFlags: NSEvent.ModifierFlags
    ) -> ShortcutCaptureDecision {
        if keyCode == 53 { // Esc cancels shortcut recording cleanly
            return .cancel
        }
        if AppSettings.isModifierKeyCode(keyCode) {
            return .ignoreModifierOnly
        }
        let carbonMods = AppSettings.carbonModifiers(from: modifierFlags)
        guard (carbonMods & AppSettings.requiredHotkeyModifierMask) != 0 else {
            return .rejectMissingModifier
        }
        return .accept(keyCode: UInt32(keyCode), modifiers: carbonMods)
    }

    public var body: some View {
        VStack(alignment: .leading, spacing: 11) {
            autoMuteCard
            excludedAppsCard
            systemCard
            privacyCard
            footerRow
        }
        .onDisappear {
            stopRecordingHotkey()
        }
        .sheet(isPresented: $showingCreditsSheet) {
            CreditsSheetView(packs: packLibrary.packs)
        }
        .alert("Reset All Settings?", isPresented: $showingResetConfirmation) {
            Button("Reset Defaults", role: .destructive) {
                resetAllSettings()
            }
            Button("Cancel", role: .cancel) {}
        } message: {
            Text("Restores volume, tone, velocity calibration, auto-mute, and excluded apps to factory defaults. Custom sound packs and Login Item registration are kept.")
        }
    }

    // MARK: - Smart Auto-Mute & Hotkey

    private var autoMuteCard: some View {
        SettingsCard(title: "AUTO-MUTE & SHORTCUTS") {
            VStack(alignment: .leading, spacing: 9) {
                VStack(alignment: .leading, spacing: 5) {
                    Toggle("Auto-Mute When Mic Active", isOn: $settings.autoMuteOnMic)
                        .font(.system(size: 11))
                        .toggleStyle(.switch)
                        .controlSize(.mini)
                        .onChange(of: settings.autoMuteOnMic) { _ in
                            KeystrokeMonitor.shared.refreshEffectiveStatus()
                        }

                    if micMonitor.isMicrophoneInUse {
                        HStack(spacing: 5) {
                            Image(systemName: "mic.fill")
                                .font(.system(size: 9.5))
                            Text("Mic in use right now")
                                .font(.system(size: 9.5, weight: .semibold))
                        }
                        .foregroundStyle(Color.klickrWarningText)
                        .padding(.horizontal, 7)
                        .padding(.vertical, 3)
                        .background(Color.orange.opacity(0.14), in: Capsule())
                    } else {
                        Text("Silences keystrokes automatically during calls or recordings without accessing microphone audio.")
                            .font(.system(size: 9.5))
                            .foregroundStyle(.secondary)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                }

                Divider()

                VStack(alignment: .leading, spacing: 6) {
                    HStack {
                        Toggle("Global Mute Hotkey", isOn: $settings.hotkeyEnabled)
                            .font(.system(size: 11))
                            .toggleStyle(.switch)
                            .controlSize(.mini)
                        Spacer()
                        Text(isRecordingHotkey ? "Press keys…" : settings.hotkeyDisplayString)
                            .font(.system(size: 9.5, weight: .bold, design: .monospaced))
                            .padding(.horizontal, 6)
                            .padding(.vertical, 2.5)
                            .background(
                                isRecordingHotkey ? Color.accentColor.opacity(0.18) : Color.secondary.opacity(0.14),
                                in: RoundedRectangle(cornerRadius: 4, style: .continuous)
                            )
                            .overlay(
                                RoundedRectangle(cornerRadius: 4, style: .continuous)
                                    .stroke(isRecordingHotkey ? Color.accentColor.opacity(0.55) : Color.clear, lineWidth: 0.75)
                            )
                            .foregroundStyle(isRecordingHotkey ? Color.accentColor : .secondary)
                    }

                    HStack(spacing: 6) {
                        if isRecordingHotkey {
                            Text("Include ⌘, ⌃, or ⌥ · Esc cancels")
                                .font(.system(size: 9.5))
                                .foregroundStyle(.secondary)
                        } else {
                            Text("Toggle Klickr on or off from any app.")
                                .font(.system(size: 9.5))
                                .foregroundStyle(.secondary)
                        }

                        Spacer()

                        Button(isRecordingHotkey ? "Cancel" : "Record…") {
                            if isRecordingHotkey {
                                stopRecordingHotkey()
                            } else {
                                startRecordingHotkey()
                            }
                        }
                        .buttonStyle(.bordered)
                        .controlSize(.mini)
                        .accessibilityLabel(isRecordingHotkey ? "Cancel recording global mute hotkey" : "Record custom global mute hotkey")

                        if !settings.isDefaultHotkey {
                            Button("Reset") {
                                stopRecordingHotkey()
                                settings.resetHotkey()
                            }
                            .buttonStyle(.bordered)
                            .controlSize(.mini)
                            .accessibilityLabel("Reset global mute hotkey to Command Shift M")
                        }
                    }

                    if let recordingHint {
                        Text(recordingHint)
                            .font(.system(size: 9.5, weight: .medium))
                            .foregroundStyle(Color.klickrWarningText)
                            .fixedSize(horizontal: false, vertical: true)
                    } else if settings.hotkeyEnabled,
                              let hotkeyError = globalHotkey.registrationError,
                              !hotkeyError.isEmpty {
                        Text(hotkeyError)
                            .font(.system(size: 9.5, weight: .medium))
                            .foregroundStyle(Color.klickrWarningText)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                }
            }
        }
    }

    // MARK: - Excluded Apps

    private var excludedAppsCard: some View {
        SettingsCard(title: "EXCLUDED APPS") {
            VStack(alignment: .leading, spacing: 8) {
                HStack {
                    Text("Silence sounds in specific apps")
                        .font(.system(size: 10))
                        .foregroundStyle(.secondary)

                    Spacer()

                    Menu {
                        let running = runningCandidateApps()
                        if !running.isEmpty {
                            Section("Running Apps") {
                                ForEach(running, id: \.bundleId) { app in
                                    Button {
                                        stopRecordingHotkey()
                                        settings.toggleExclusion(bundleId: app.bundleId)
                                        KeystrokeMonitor.shared.refreshEffectiveStatus()
                                    } label: {
                                        Text(app.name)
                                    }
                                }
                            }
                            Divider()
                        }
                        Button("Choose Application…") {
                            stopRecordingHotkey()
                            chooseApplicationToExclude()
                        }
                    } label: {
                        HStack(spacing: 3) {
                            Image(systemName: "plus")
                                .font(.system(size: 9, weight: .bold))
                            Text("Add App")
                                .font(.system(size: 10, weight: .medium))
                        }
                    }
                    .menuStyle(.borderlessButton)
                    .fixedSize()
                    .accessibilityLabel("Add excluded application")
                }

                if settings.excludedBundleIds.isEmpty {
                    Text("No excluded apps yet. Add DAWs, call apps, or games to mute automatically when focused.")
                        .font(.system(size: 9.5))
                        .foregroundStyle(.secondary.opacity(0.85))
                        .fixedSize(horizontal: false, vertical: true)
                        .padding(.vertical, 4)
                } else {
                    VStack(spacing: 5) {
                        ForEach(settings.excludedBundleIds.sorted(), id: \.self) { bundleId in
                            ExcludedAppRow(bundleId: bundleId) {
                                settings.toggleExclusion(bundleId: bundleId)
                                KeystrokeMonitor.shared.refreshEffectiveStatus()
                            }
                        }
                    }
                }
            }
        }
    }

    // MARK: - System

    private var systemCard: some View {
        SettingsCard(title: "SYSTEM") {
            VStack(alignment: .leading, spacing: 5) {
                Toggle("Launch Klickr at Login", isOn: $settings.launchAtLogin)
                    .font(.system(size: 11))
                    .toggleStyle(.switch)
                    .controlSize(.mini)
                    .onChange(of: settings.launchAtLogin) { _ in
                        evaluateLaunchAtLoginStatus()
                    }
                    .onChange(of: settings.lastLaunchAtLoginError) { _ in
                        evaluateLaunchAtLoginStatus()
                    }

                if let notice = launchAtLoginNotice {
                    HStack(spacing: 6) {
                        Image(systemName: "exclamationmark.triangle.fill")
                            .font(.system(size: 9.5))
                            .foregroundStyle(Color.klickrWarningText)
                        Text(notice)
                            .font(.system(size: 9.5, weight: .medium))
                            .foregroundStyle(Color.klickrWarningText)
                            .fixedSize(horizontal: false, vertical: true)
                        Spacer(minLength: 4)
                        if SMAppService.mainApp.status == .requiresApproval {
                            Button("Open Login Items") {
                                SMAppService.openSystemSettingsLoginItems()
                            }
                            .buttonStyle(.link)
                            .font(.system(size: 9.5, weight: .semibold))
                        }
                    }
                } else {
                    Text("Synced with macOS Login Items. Install Klickr.app in Applications for best reliability.")
                        .font(.system(size: 9.5))
                        .foregroundStyle(.secondary)
                        .fixedSize(horizontal: false, vertical: true)
                }

                Divider()

                HStack {
                    Text("Restore factory preferences")
                        .font(.system(size: 9.5))
                        .foregroundStyle(.secondary)
                    Spacer()
                    Button("Reset Defaults…") {
                        stopRecordingHotkey()
                        showingResetConfirmation = true
                    }
                    .buttonStyle(.bordered)
                    .controlSize(.small)
                    .accessibilityLabel("Reset all Klickr settings to defaults")
                }
            }
            .onAppear {
                evaluateLaunchAtLoginStatus()
            }
        }
    }

    private func evaluateLaunchAtLoginStatus() {
        if let error = settings.lastLaunchAtLoginError, !error.isEmpty {
            launchAtLoginNotice = error
            return
        }
        switch SMAppService.mainApp.status {
        case .requiresApproval:
            launchAtLoginNotice = "Approve Klickr in System Settings → Login Items."
        case .notFound:
            launchAtLoginNotice = settings.launchAtLogin
                ? "Login item unavailable until Klickr.app is installed in Applications."
                : nil
        case .enabled, .notRegistered:
            launchAtLoginNotice = nil
        @unknown default:
            launchAtLoginNotice = nil
        }
    }

    // MARK: - Privacy & Credits

    private var privacyCard: some View {
        SettingsCard(title: "PRIVACY & CREDITS") {
            VStack(alignment: .leading, spacing: 8) {
                HStack(alignment: .top, spacing: 8) {
                    Image(systemName: "checkmark.shield.fill")
                        .font(.system(size: 15))
                        .foregroundStyle(Color.klickrSuccessText)

                    VStack(alignment: .leading, spacing: 2) {
                        Text("Zero Keystroke Logging")
                            .font(.system(size: 11, weight: .semibold))
                        Text("Key presses trigger sounds locally. Klickr never saves or sends typed text. It pauses while macOS Secure Input is active. Some password fields do not enable it. Use mute or exclude sensitive apps.")
                            .font(.system(size: 9.5))
                            .foregroundStyle(.secondary)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                }

                Divider()

                HStack {
                    Text("Klickr \(appVersionDisplay)")
                        .font(.system(size: 9.5, weight: .medium, design: .monospaced))
                        .foregroundStyle(.secondary)

                    Spacer()

                    Button("Licenses & Credits…") {
                        stopRecordingHotkey()
                        showingCreditsSheet = true
                    }
                    .buttonStyle(.bordered)
                    .controlSize(.small)
                    .accessibilityLabel("View sound pack licenses and credits")
                }
            }
        }
    }

    // MARK: - Footer

    private var footerRow: some View {
        HStack {
            Button {
                stopRecordingHotkey()
                KeystrokeMonitor.openAccessibilitySettings()
            } label: {
                HStack(spacing: 4) {
                    Image(systemName: "accessibility")
                        .font(.system(size: 10))
                    Text("Accessibility Settings")
                        .font(.system(size: 10.5))
                }
            }
            .buttonStyle(.plain)
            .foregroundStyle(.secondary)

            Spacer()

            Button("Quit Klickr") {
                NSApplication.shared.terminate(nil)
            }
            .buttonStyle(.plain)
            .font(.system(size: 10.5, weight: .semibold))
            .foregroundStyle(.red)
        }
        .padding(.horizontal, 2)
        .padding(.top, 2)
    }

    // MARK: - Helpers

    private struct CandidateApp {
        let name: String
        let bundleId: String
    }

    private func runningCandidateApps() -> [CandidateApp] {
        let selfId = Bundle.main.bundleIdentifier ?? "com.klickr.app"
        let excluded = Set(settings.excludedBundleIds)
        var seen = Set<String>()
        return NSWorkspace.shared.runningApplications
            .filter { $0.activationPolicy == .regular && !$0.isTerminated && $0.bundleURL != nil }
            .compactMap { app -> CandidateApp? in
                guard let id = app.bundleIdentifier,
                      id != selfId,
                      !excluded.contains(id),
                      !seen.contains(id) else {
                    return nil
                }
                seen.insert(id)
                let name = app.localizedName ?? id
                return CandidateApp(name: name, bundleId: id)
            }
            .sorted { $0.name.localizedCaseInsensitiveCompare($1.name) == .orderedAscending }
    }

    @MainActor
    private func chooseApplicationToExclude() {
        let panel = NSOpenPanel()
        panel.title = "Choose Application to Exclude"
        panel.directoryURL = URL(fileURLWithPath: "/Applications")
        panel.allowedContentTypes = [.applicationBundle]
        panel.canChooseFiles = true
        panel.canChooseDirectories = false
        panel.allowsMultipleSelection = false
        panel.prompt = "Exclude"

        var chosenURL: URL?
        let runPanel = {
            NSApp.activate(ignoringOtherApps: true)
            if panel.runModal() == .OK {
                chosenURL = panel.url
            }
        }
        if let appDelegate = AppDelegate.shared {
            appDelegate.withModalPanel(runPanel)
        } else {
            runPanel()
        }
        guard let url = chosenURL,
              let bundle = Bundle(url: url),
              let bundleId = bundle.bundleIdentifier else {
            return
        }

        if !settings.excludedBundleIds.contains(bundleId) {
            settings.toggleExclusion(bundleId: bundleId)
            KeystrokeMonitor.shared.refreshEffectiveStatus()
        }
    }

    @MainActor
    private func startRecordingHotkey() {
        stopRecordingHotkey()
        isRecordingHotkey = true
        recordingHint = nil
        AppDelegate.shared?.isRecordingHotkey = true
        GlobalHotkey.shared.setRecordingPaused(true)

        hotkeyMonitor = NSEvent.addLocalMonitorForEvents(matching: .keyDown) { event in
            let decision = Self.evaluateShortcutKeyEvent(
                keyCode: event.keyCode,
                modifierFlags: event.modifierFlags
            )
            switch decision {
            case .cancel:
                stopRecordingHotkey()
                return nil
            case .ignoreModifierOnly:
                return nil
            case .rejectMissingModifier:
                recordingHint = "Include at least one modifier key (⌘, ⌃, or ⌥)."
                return nil
            case .accept(let keyCode, let modifiers):
                settings.setHotkey(keyCode: keyCode, modifiers: modifiers)
                if !settings.hotkeyEnabled {
                    settings.hotkeyEnabled = true
                }
                stopRecordingHotkey()
                return nil
            }
        }
    }

    @MainActor
    private func stopRecordingHotkey() {
        if let hotkeyMonitor {
            NSEvent.removeMonitor(hotkeyMonitor)
            self.hotkeyMonitor = nil
        }
        isRecordingHotkey = false
        recordingHint = nil
        AppDelegate.shared?.isRecordingHotkey = false
        GlobalHotkey.shared.setRecordingPaused(false)
    }

    private func resetAllSettings() {
        stopRecordingHotkey()
        settings.resetAllDefaults()
        let fallbackPack = packLibrary.pack(withId: settings.selectedPackId) ?? packLibrary.packs.first
        if let pack = fallbackPack {
            if settings.selectedPackId != pack.id {
                settings.selectedPackId = pack.id
            }
            SoundEngine.shared.loadPack(pack)
        }
        SoundEngine.shared.applyMixSettings(settings.snapshot())
        KeystrokeMonitor.shared.refreshEffectiveStatus()
    }

    private var appVersionDisplay: String {
        let version = Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String ?? "2.4.0"
        let build = Bundle.main.object(forInfoDictionaryKey: "CFBundleVersion") as? String
        if let build, !build.isEmpty {
            return "v\(version) (\(build))"
        }
        return "v\(version)"
    }
}

private struct ExcludedAppRow: View {
    let bundleId: String
    let onRemove: () -> Void

    private var resolvedInfo: (name: String, icon: NSImage?) {
        guard let url = NSWorkspace.shared.urlForApplication(withBundleIdentifier: bundleId) else {
            return (bundleId, nil)
        }
        let name = FileManager.default.displayName(atPath: url.path)
            .replacingOccurrences(of: ".app", with: "")
        let icon = NSWorkspace.shared.icon(forFile: url.path)
        return (name, icon)
    }

    var body: some View {
        let info = resolvedInfo
        HStack(spacing: 8) {
            if let icon = info.icon {
                Image(nsImage: icon)
                    .resizable()
                    .frame(width: 20, height: 20)
                    .accessibilityHidden(true)
            } else {
                Image(systemName: "app.fill")
                    .font(.system(size: 14))
                    .foregroundStyle(.secondary)
                    .frame(width: 20, height: 20)
                    .accessibilityHidden(true)
            }

            VStack(alignment: .leading, spacing: 1) {
                Text(info.name)
                    .font(.system(size: 10.5, weight: .medium))
                    .lineLimit(1)
                Text(bundleId)
                    .font(.system(size: 9.5, design: .monospaced))
                    .foregroundStyle(.secondary)
                    .lineLimit(1)
            }

            Spacer()

            Button(action: onRemove) {
                Image(systemName: "xmark.circle.fill")
                    .font(.system(size: 12))
                    .foregroundStyle(.secondary)
            }
            .buttonStyle(.plain)
            .help("Remove \(info.name) from exclusions")
            .accessibilityLabel("Remove \(info.name) from excluded apps")
        }
        .padding(.horizontal, 7)
        .padding(.vertical, 4)
        .background(Color.primary.opacity(0.04), in: RoundedRectangle(cornerRadius: 7, style: .continuous))
    }
}

private struct CreditsSheetView: View {
    let packs: [SoundPack]
    @Environment(\.dismiss) private var dismiss

    private var creditsFileURL: URL? {
        let candidates: [URL?] = [
            Bundle.main.resourceURL?.appendingPathComponent("CREDITS.md"),
            Bundle.main.bundleURL.appendingPathComponent("Contents/Resources/CREDITS.md"),
            URL(fileURLWithPath: FileManager.default.currentDirectoryPath).appendingPathComponent("CREDITS.md")
        ]
        return candidates.compactMap { $0 }.first { FileManager.default.fileExists(atPath: $0.path) }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            HStack {
                VStack(alignment: .leading, spacing: 2) {
                    Text("Licenses & Sound Pack Credits")
                        .font(.system(size: 13.5, weight: .bold))
                    Text("\(packs.count) installed sound packs")
                        .font(.system(size: 10))
                        .foregroundStyle(.secondary)
                }

                Spacer()

                if let creditsURL = creditsFileURL {
                    Button("Open CREDITS.md") {
                        NSWorkspace.shared.open(creditsURL)
                    }
                    .controlSize(.small)
                }

                Button("Done") {
                    dismiss()
                }
                .keyboardShortcut(.cancelAction)
                .controlSize(.small)
            }

            Divider()

            ScrollView(.vertical, showsIndicators: true) {
                LazyVStack(alignment: .leading, spacing: 7) {
                    ForEach(packs) { pack in
                        VStack(alignment: .leading, spacing: 3) {
                            HStack(spacing: 6) {
                                Text(pack.name)
                                    .font(.system(size: 11, weight: .semibold))
                                if let license = pack.license, !license.isEmpty {
                                    Text(license)
                                        .font(.system(size: 9.5, weight: .bold, design: .monospaced))
                                        .padding(.horizontal, 4.5)
                                        .padding(.vertical, 1)
                                        .background(Color.accentColor.opacity(0.14), in: Capsule())
                                        .foregroundStyle(Color.accentColor)
                                }
                                if pack.isCustom {
                                    Text("Custom")
                                        .font(.system(size: 9.5, weight: .bold))
                                        .padding(.horizontal, 4.5)
                                        .padding(.vertical, 1)
                                        .background(Color.indigo.opacity(0.14), in: Capsule())
                                        .foregroundStyle(.indigo)
                                }
                                Spacer()
                            }

                            Text(pack.author.isEmpty ? "Unknown author" : "By \(pack.author)")
                                .font(.system(size: 9.5))
                                .foregroundStyle(.secondary)

                            if let rawURL = pack.sourceURL,
                               let url = URL(string: rawURL),
                               url.scheme == "https" || url.scheme == "http" {
                                Link(rawURL, destination: url)
                                    .font(.system(size: 9.5))
                                    .lineLimit(1)
                                    .truncationMode(.middle)
                            }
                        }
                        .padding(8)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .background(Color(nsColor: .controlBackgroundColor).opacity(0.65), in: RoundedRectangle(cornerRadius: 8, style: .continuous))
                    }
                }
            }
        }
        .padding(14)
        .frame(width: 332, height: 420)
    }
}
