import AppKit
import Combine
import Foundation
import SwiftUI

@MainActor
public enum AccessibilityAnnouncer {
    public static func announce(_ message: String) {
        let trimmed = message.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty, let app = NSApp else { return }
        let element: Any = app.mainWindow ?? (app as Any)
        NSAccessibility.post(
            element: element,
            notification: .announcementRequested,
            userInfo: [
                .announcement: trimmed,
                .priority: NSAccessibilityPriorityLevel.medium.rawValue
            ]
        )
    }
}

@MainActor
public final class AppDelegate: NSObject, NSApplicationDelegate, NSPopoverDelegate {
    public static weak var shared: AppDelegate?

    public var isRecordingHotkey: Bool = false

    private var statusItem: NSStatusItem?
    private var popover: NSPopover?
    private let navigationState = PopoverNavigationState()
    private var cancellables = Set<AnyCancellable>()
    private var activeObserver: NSObjectProtocol?
    private var keyDownMonitor: Any?

    public enum KeyDownAction: Equatable, Sendable {
        case passThrough
        case swallow
        case closePopover
    }

    /// Pure routing policy for `keyDown` events inside Klickr's popover so typing to test
    /// sound packs never falls through to `NSWindow.noResponder(for:)` (`NSBeep()`).
    public static func keyDownAction(
        keyCode: UInt16,
        hasCommandOrControl: Bool,
        isTextInputFocused: Bool,
        isInteractiveControlFocused: Bool
    ) -> KeyDownAction {
        if hasCommandOrControl {
            return .passThrough
        }
        if isTextInputFocused {
            return .passThrough
        }
        if keyCode == 48 { // Tab — keyboard navigation
            return .passThrough
        }
        if keyCode == 53 { // Escape — dismiss popover silently
            return .closePopover
        }
        if isInteractiveControlFocused {
            // Space (49), Return (36), Keypad Enter (76), Arrows (123–126)
            switch keyCode {
            case 49, 36, 76, 123, 124, 125, 126:
                return .passThrough
            default:
                return .swallow
            }
        }
        return .swallow
    }

    public static func shouldSwallowKeyDown(
        keyCode: UInt16,
        hasCommandOrControl: Bool,
        isTextInputFocused: Bool,
        isInteractiveControlFocused: Bool
    ) -> Bool {
        keyDownAction(
            keyCode: keyCode,
            hasCommandOrControl: hasCommandOrControl,
            isTextInputFocused: isTextInputFocused,
            isInteractiveControlFocused: isInteractiveControlFocused
        ) != .passThrough
    }

    public func applicationDidFinishLaunching(_ notification: Notification) {
        Self.shared = self

        // Single-instance handoff: after a permissions relaunch the previous
        // instance may still be alive holding the global hotkey / event tap.
        // Ask it to terminate before registering our own.
        terminateOtherInstances()

        // 1. Load sound pack library once at startup.
        PackLibrary.shared.reload()

        // 2. Initialize audio, motion, and mic-activity engines.
        _ = SoundEngine.shared
        _ = AccelerometerReader.shared
        AccelerometerReader.shared.setLiveTelemetryEnabled(false)
        _ = AudioActivityMonitor.shared

        // 3. Load initial selected pack (fallback to first available if saved pack vanished).
        let settings = AppSettings.shared
        let selectedPack = PackLibrary.shared.pack(withId: settings.selectedPackId)
            ?? PackLibrary.shared.packs.first
        if let pack = selectedPack {
            if settings.selectedPackId != pack.id {
                settings.selectedPackId = pack.id
            }
            SoundEngine.shared.loadPack(pack)
        }
        SoundEngine.shared.applyMixSettings(settings.snapshot())

        // 4. Sync Launch at Login status with macOS Login Items.
        settings.syncLaunchAtLoginStatus()

        // 5. Start authoritative keystroke monitor.
        KeystrokeMonitor.shared.start()

        // 6. Register dynamic global mute hotkey.
        registerGlobalMuteHotkey(
            enabled: settings.hotkeyEnabled,
            keyCode: settings.hotkeyKeyCode,
            modifiers: settings.hotkeyModifiers
        )

        // 7. Set up dynamic menu bar item and popover.
        setupStatusBar()
        bindReactiveUpdates()

        // Show setup once to users without input access. Keep subsequent
        // login launches quiet and leave the card available in the menu bar.
        DispatchQueue.main.async { [weak self] in
            guard let self, let button = self.statusItem?.button,
                  let popover = self.popover, !popover.isShown,
                  Self.shouldPresentSetup(
                    enabled: AppSettings.shared.isEnabled,
                    alreadyShown: UserDefaults.standard.bool(forKey: "hasShownInputSetup"),
                    hasTap: KeystrokeMonitor.shared.hasActiveTap,
                    inputMonitoring: KeystrokeMonitor.isInputMonitoringGranted()
                  ) else { return }
            self.showPopover(relativeTo: button)
            if popover.isShown {
                UserDefaults.standard.set(true, forKey: "hasShownInputSetup")
            }
        }

        // 8. Refresh permissions & login-item state whenever app regains focus.
        activeObserver = NotificationCenter.default.addObserver(
            forName: NSApplication.didBecomeActiveNotification,
            object: nil,
            queue: .main
        ) { [weak self] _ in
            MainActor.assumeIsolated {
                KeystrokeMonitor.shared.refreshPermissionsAndStatus()
                AppSettings.shared.syncLaunchAtLoginStatus()
                self?.updateStatusItemAppearance()
            }
        }
    }

    nonisolated public static func shouldPresentSetup(
        enabled: Bool, alreadyShown: Bool, hasTap: Bool, inputMonitoring: Bool
    ) -> Bool {
        enabled && !alreadyShown && !hasTap && !inputMonitoring
    }

    public func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool {
        false
    }

    public func applicationWillTerminate(_ notification: Notification) {
        removeKeyDownMonitor()
        cancellables.removeAll()
        if let activeObserver {
            NotificationCenter.default.removeObserver(activeObserver)
            self.activeObserver = nil
        }
        KeystrokeMonitor.shared.stop()
        AccelerometerReader.shared.stop()
        AudioActivityMonitor.shared.stop()
        GlobalHotkey.shared.unregister()
        PackLibrary.shared.commitPendingRemoval()
    }

    private static let interactiveAccessibilityRoles: Set<NSAccessibility.Role> = [
        .button, .checkBox, .radioButton, .popUpButton, .slider,
        .disclosureTriangle, .incrementor, .comboBox, .menuButton,
        .link, .tabGroup, .menuItem
    ]

    public static func isInteractiveAccessibilityRole(_ role: NSAccessibility.Role?) -> Bool {
        guard let role else { return false }
        if interactiveAccessibilityRoles.contains(role) {
            return true
        }
        return role.rawValue == "AXSwitch" || role.rawValue == "AXTab"
    }

    private func terminateOtherInstances() {
        guard let bundleId = Bundle.main.bundleIdentifier else { return }
        let ownPID = ProcessInfo.processInfo.processIdentifier
        for app in NSRunningApplication.runningApplications(withBundleIdentifier: bundleId)
        where app.processIdentifier != ownPID && !app.isTerminated {
            _ = app.terminate()
        }
    }

    /// Launches a fresh instance of Klickr and terminates this one once the relaunch succeeds
    /// (used after granting Accessibility + Input Monitoring permissions).
    public static func relaunchApp() {
        let config = NSWorkspace.OpenConfiguration()
        config.createsNewApplicationInstance = true
        NSWorkspace.shared.openApplication(at: Bundle.main.bundleURL, configuration: config) { _, error in
            guard error == nil else { return }
            DispatchQueue.main.async {
                NSApp.terminate(nil)
            }
        }
    }

    /// Keeps the transient popover open while an `NSOpenPanel` modal runs.
    public func withModalPanel(_ action: () -> Void) {
        guard let popover else {
            action()
            return
        }
        let previousBehavior = popover.behavior
        popover.behavior = .applicationDefined
        defer {
            popover.behavior = previousBehavior
            if popover.isShown {
                popover.contentViewController?.view.window?.makeKey()
                NSApp.activate(ignoringOtherApps: true)
            }
        }
        action()
    }

    // MARK: - NSPopoverDelegate

    public func popoverWillShow(_ notification: Notification) {
        AccelerometerReader.shared.setLiveTelemetryEnabled(true)
        installKeyDownMonitor()
    }

    public func popoverDidClose(_ notification: Notification) {
        removeKeyDownMonitor()
        AccelerometerReader.shared.setLiveTelemetryEnabled(false)
    }

    // MARK: - Popover Key-Down Swallow Monitor (prevents NSBeep while testing packs)

    private func installKeyDownMonitor() {
        guard keyDownMonitor == nil else { return }
        keyDownMonitor = NSEvent.addLocalMonitorForEvents(matching: .keyDown) { [weak self] event in
            let windowNumber = event.windowNumber
            let keyCode = event.keyCode
            let isAutoRepeat = event.isARepeat
            let modifierFlags = event.modifierFlags
            let eventTimestamp = event.timestamp
            let hasCommandOrControl = modifierFlags.contains(.command)
                || modifierFlags.contains(.control)
            let shouldConsume = MainActor.assumeIsolated {
                self?.handleLocalKeyDown(
                    windowNumber: windowNumber,
                    keyCode: keyCode,
                    isAutoRepeat: isAutoRepeat,
                    modifierFlags: modifierFlags,
                    eventTimestamp: eventTimestamp,
                    hasCommandOrControl: hasCommandOrControl
                ) ?? false
            }
            return shouldConsume ? nil : event
        }
    }

    private func removeKeyDownMonitor() {
        if let keyDownMonitor {
            NSEvent.removeMonitor(keyDownMonitor)
            self.keyDownMonitor = nil
        }
    }

    private func handleLocalKeyDown(
        windowNumber: Int,
        keyCode: UInt16,
        isAutoRepeat: Bool,
        modifierFlags: NSEvent.ModifierFlags,
        eventTimestamp: TimeInterval,
        hasCommandOrControl: Bool
    ) -> Bool {
        guard !isRecordingHotkey,
              let popover,
              let popoverWindow = popover.contentViewController?.view.window,
              popoverWindow.windowNumber == windowNumber else {
            return false
        }
        let responder = popoverWindow.firstResponder
        let action = Self.keyDownAction(
            keyCode: keyCode,
            hasCommandOrControl: hasCommandOrControl,
            isTextInputFocused: Self.isTextInput(responder),
            isInteractiveControlFocused: Self.isInteractiveControl(responder)
        )
        switch action {
        case .passThrough:
            return false
        case .swallow:
            // Preserve pre-TCC audible audition without letting unhandled keys trigger NSBeep.
            if !KeystrokeMonitor.shared.hasActiveTap {
                KeystrokeMonitor.shared.handleLocalAuditionKeyDown(
                    keyCode: keyCode,
                    isAutoRepeat: isAutoRepeat,
                    modifierFlags: modifierFlags,
                    eventTimestamp: eventTimestamp
                )
            }
            return true
        case .closePopover:
            popover.performClose(nil)
            return true
        }
    }

    private static func isTextInput(_ responder: NSResponder?) -> Bool {
        if let textView = responder as? NSTextView {
            return textView.isEditable
        }
        return responder is NSTextField
    }

    private static func isInteractiveControl(_ responder: NSResponder?) -> Bool {
        if let control = responder as? NSControl {
            return !(control is NSTextField)
        }
        // SwiftUI `.plain` buttons keep `firstResponder` on the hosting view while exposing
        // the focused button/control via `accessibilityFocusedUIElement()`.
        if let focusedElement = (responder as? NSView)?.accessibilityFocusedUIElement as? NSAccessibilityProtocol {
            return isInteractiveAccessibilityRole(focusedElement.accessibilityRole())
        }
        return false
    }

    // MARK: - Status Item & Popover Setup

    private func setupStatusBar() {
        let item = NSStatusBar.system.statusItem(withLength: NSStatusItem.squareLength)
        statusItem = item

        if let button = item.button {
            button.target = self
            button.action = #selector(handleStatusItemClick(_:))
            button.sendAction(on: [.leftMouseUp, .rightMouseUp])
            button.imagePosition = .imageOnly
        }

        let popover = NSPopover()
        popover.contentSize = NSSize(width: PopoverLayout.width, height: PopoverLayout.height)
        popover.behavior = .transient
        popover.animates = !NSWorkspace.shared.accessibilityDisplayShouldReduceMotion
        popover.delegate = self
        popover.contentViewController = NSHostingController(
            rootView: PopoverView(navigation: navigationState)
        )
        self.popover = popover

        updateStatusItemAppearance()
    }

    private func bindReactiveUpdates() {
        let settings = AppSettings.shared

        Publishers.CombineLatest3(
            KeystrokeMonitor.shared.$status,
            settings.$isEnabled,
            AudioActivityMonitor.shared.$isMicrophoneInUse
        )
        .receive(on: DispatchQueue.main)
        .sink { [weak self] _, _, _ in
            self?.updateStatusItemAppearance()
        }
        .store(in: &cancellables)

        settings.$isEnabled
            .dropFirst()
            .removeDuplicates()
            .receive(on: DispatchQueue.main)
            .sink { _ in
                KeystrokeMonitor.shared.refreshEffectiveStatus()
            }
            .store(in: &cancellables)

        Publishers.CombineLatest3(
            settings.$hotkeyEnabled,
            settings.$hotkeyKeyCode,
            settings.$hotkeyModifiers
        )
        .removeDuplicates { lhs, rhs in
            lhs.0 == rhs.0 && lhs.1 == rhs.1 && lhs.2 == rhs.2
        }
        .dropFirst()
        .receive(on: DispatchQueue.main)
        .sink { [weak self] _, _, _ in
            let snap = AppSettings.shared.snapshot()
            self?.registerGlobalMuteHotkey(
                enabled: snap.hotkeyEnabled,
                keyCode: snap.hotkeyKeyCode,
                modifiers: snap.hotkeyModifiers
            )
        }
        .store(in: &cancellables)

        Publishers.CombineLatest(
            AudioActivityMonitor.shared.$isMicrophoneInUse,
            settings.$autoMuteOnMic
        )
        .map { micInUse, autoMute in micInUse && autoMute }
        .removeDuplicates()
        .dropFirst()
        .receive(on: DispatchQueue.main)
        .sink { isMicAutoMuted in
            guard AppSettings.shared.isEnabled else { return }
            let message = isMicAutoMuted
                ? "Klickr auto-muted while microphone is active"
                : "Microphone inactive, Klickr keyboard sounds resumed"
            AccessibilityAnnouncer.announce(message)
        }
        .store(in: &cancellables)
    }

    private func registerGlobalMuteHotkey(
        enabled: Bool,
        keyCode: UInt32,
        modifiers: UInt32,
        retryAttempt: Int = 0
    ) {
        GlobalHotkey.shared.register(
            keyCode: keyCode,
            modifiers: modifiers,
            enabled: enabled
        ) {
            Task { @MainActor in
                AppDelegate.toggleMuteFromHotkey()
            }
        }

        // If a previous instance was still holding the shortcut during a
        // relaunch handoff, registration fails with a conflict; retry a
        // couple of times once it has had a chance to quit.
        guard enabled, retryAttempt < 2 else { return }
        let delay = retryAttempt == 0 ? 0.6 : 1.5
        DispatchQueue.main.asyncAfter(deadline: .now() + delay) { [weak self] in
            MainActor.assumeIsolated {
                guard let self, !GlobalHotkey.shared.isRegistered else { return }
                let settings = AppSettings.shared
                guard settings.hotkeyEnabled,
                      settings.hotkeyKeyCode == keyCode,
                      settings.hotkeyModifiers == modifiers else { return }
                self.registerGlobalMuteHotkey(
                    enabled: enabled,
                    keyCode: keyCode,
                    modifiers: modifiers,
                    retryAttempt: retryAttempt + 1
                )
            }
        }
    }

    public static func toggleMuteFromHotkey() {
        let nextEnabled = !AppSettings.shared.isEnabled
        AppSettings.shared.isEnabled = nextEnabled
        let message = nextEnabled
            ? "Klickr keyboard sounds enabled"
            : "Klickr keyboard sounds muted"
        AccessibilityAnnouncer.announce(message)
    }

    private func updateStatusItemAppearance() {
        guard let button = statusItem?.button else { return }
        let state = MenuBarIconState.from(
            monitorStatus: KeystrokeMonitor.shared.status,
            isEnabled: AppSettings.shared.isEnabled
        )
        let image = MenuBarIconRenderer.image(for: state)
        button.image = image
        button.toolTip = state.accessibilityDescription
        button.setAccessibilityLabel(state.accessibilityDescription)
    }

    // MARK: - Interactions

    @objc private func handleStatusItemClick(_ sender: AnyObject?) {
        let event = NSApp.currentEvent
        let isRightClick = event?.type == .rightMouseUp
            || (event?.type == .leftMouseUp && event?.modifierFlags.contains(.control) == true)

        if isRightClick {
            presentContextMenu()
        } else {
            togglePopover(sender)
        }
    }

    private func togglePopover(_ sender: AnyObject?) {
        guard let popover, let button = statusItem?.button else { return }

        if popover.isShown {
            popover.performClose(sender)
        } else {
            KeystrokeMonitor.shared.refreshPermissionsAndStatus()
            showPopover(relativeTo: button)
        }
    }

    private func showPopover(relativeTo button: NSStatusBarButton) {
        guard let popover else { return }
        popover.animates = !NSWorkspace.shared.accessibilityDisplayShouldReduceMotion
        popover.show(relativeTo: button.bounds, of: button, preferredEdge: .minY)
        popover.contentViewController?.view.window?.makeKey()
        NSApp.activate(ignoringOtherApps: true)
    }

    // MARK: - Right-Click Context Menu

    private func presentContextMenu() {
        guard let button = statusItem?.button else { return }
        popover?.performClose(nil)

        let menu = NSMenu(title: "Klickr")
        menu.autoenablesItems = false

        let iconState = MenuBarIconState.from(
            monitorStatus: KeystrokeMonitor.shared.status,
            isEnabled: AppSettings.shared.isEnabled
        )
        let statusHeader = NSMenuItem(title: iconState.accessibilityDescription, action: nil, keyEquivalent: "")
        statusHeader.isEnabled = false
        menu.addItem(statusHeader)

        menu.addItem(.separator())

        let settings = AppSettings.shared
        let toggleTitle = settings.isEnabled ? "Mute Sounds" : "Resume Sounds"
        let keyEquiv = settings.hotkeyEnabled ? AppSettings.menuKeyEquivalent(for: settings.hotkeyKeyCode) : ""
        let toggleItem = NSMenuItem(title: toggleTitle, action: #selector(toggleMuteFromMenu), keyEquivalent: keyEquiv)
        if settings.hotkeyEnabled && !keyEquiv.isEmpty {
            toggleItem.keyEquivalentModifierMask = AppSettings.cocoaModifierFlags(from: settings.hotkeyModifiers)
        } else {
            toggleItem.keyEquivalentModifierMask = []
        }
        toggleItem.target = self
        menu.addItem(toggleItem)

        // Sound pack submenu
        let packMenuItem = NSMenuItem(title: "Sound Pack", action: nil, keyEquivalent: "")
        let packSubmenu = NSMenu(title: "Sound Pack")
        let selectedId = AppSettings.shared.selectedPackId
        let packs = PackLibrary.shared.packs

        if packs.isEmpty {
            let emptyItem = NSMenuItem(title: "No packs available", action: nil, keyEquivalent: "")
            emptyItem.isEnabled = false
            packSubmenu.addItem(emptyItem)
        } else {
            for pack in packs {
                let item = NSMenuItem(
                    title: pack.name,
                    action: #selector(selectPackFromMenu(_:)),
                    keyEquivalent: ""
                )
                item.target = self
                item.representedObject = pack.id
                item.state = (pack.id == selectedId) ? .on : .off
                packSubmenu.addItem(item)
            }
        }
        packMenuItem.submenu = packSubmenu
        menu.addItem(packMenuItem)

        menu.addItem(.separator())

        let openItem = NSMenuItem(title: "Open Klickr", action: #selector(openPlayTabFromMenu), keyEquivalent: "")
        openItem.target = self
        menu.addItem(openItem)

        let prefsItem = NSMenuItem(title: "Open Preferences…", action: #selector(openPreferencesFromMenu), keyEquivalent: ",")
        prefsItem.target = self
        menu.addItem(prefsItem)

        menu.addItem(.separator())

        let quitItem = NSMenuItem(title: "Quit Klickr", action: #selector(quitFromMenu), keyEquivalent: "q")
        quitItem.target = self
        menu.addItem(quitItem)

        menu.popUp(positioning: nil, at: NSPoint(x: 0, y: button.bounds.height + 4), in: button)
    }

    @objc private func toggleMuteFromMenu() {
        AppSettings.shared.isEnabled.toggle()
    }

    @objc private func selectPackFromMenu(_ sender: NSMenuItem) {
        guard let packId = sender.representedObject as? String,
              let pack = PackLibrary.shared.pack(withId: packId) else {
            return
        }
        AppSettings.shared.selectedPackId = pack.id
        SoundEngine.shared.loadPack(pack)
    }

    @objc private func openPlayTabFromMenu() {
        navigationState.selectedTab = .play
        if let button = statusItem?.button {
            showPopover(relativeTo: button)
        }
    }

    @objc private func openPreferencesFromMenu() {
        navigationState.selectedTab = .feel
        if let button = statusItem?.button {
            showPopover(relativeTo: button)
        }
    }

    @objc private func quitFromMenu() {
        NSApplication.shared.terminate(nil)
    }
}
