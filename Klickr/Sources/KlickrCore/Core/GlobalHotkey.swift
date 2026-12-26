import Foundation
import Carbon
import Combine

/// Registers the global mute toggle hotkey dynamically via Carbon `RegisterEventHotKey`.
/// Requires no Accessibility or Input Monitoring permissions and uses zero polling.
public final class GlobalHotkey: ObservableObject, @unchecked Sendable {
    public static let shared = GlobalHotkey()

    public enum RegistrationInputError: Equatable, Sendable {
        case missingModifier
        case modifierOnlyKeyCode
        case invalidKeyCode(UInt32)

        public var message: String {
            switch self {
            case .missingModifier:
                return "Hotkey must include ⌘, ⌃, or ⌥."
            case .modifierOnlyKeyCode:
                return "Hotkey must include a non-modifier key."
            case .invalidKeyCode(let code):
                return "Unsupported hotkey key code (\(code))."
            }
        }
    }

    @Published public private(set) var registrationError: String? = nil

    private static let hotKeySignature: OSType = 0x4B4C_434B // 'KLCK'
    private static let muteHotKeyID: UInt32 = 1

    private let lock = NSLock()
    private var hotKeyRef: EventHotKeyRef?
    private var eventHandlerRef: EventHandlerRef?
    private var muteHandler: (@Sendable () -> Void)?
    private var desiredEnabled = false
    private var desiredKeyCode: UInt32 = AppSettings.defaultHotkeyKeyCode
    private var desiredModifiers: UInt32 = AppSettings.defaultHotkeyModifiers
    private var registeredKeyCode: UInt32?
    private var registeredModifiers: UInt32?
    private var pausedForRecording = false

    private init() {}

    public static func validateInputs(keyCode: UInt32, modifiers: UInt32) -> RegistrationInputError? {
        guard keyCode <= 127 else {
            return .invalidKeyCode(keyCode)
        }
        if AppSettings.isModifierKeyCode(UInt16(keyCode)) {
            return .modifierOnlyKeyCode
        }
        if (modifiers & AppSettings.requiredHotkeyModifierMask) == 0 {
            return .missingModifier
        }
        return nil
    }

    public var isRegistered: Bool {
        lock.lock()
        defer { lock.unlock() }
        return hotKeyRef != nil
    }

    public var desiredShortcut: (keyCode: UInt32, modifiers: UInt32) {
        lock.lock()
        defer { lock.unlock() }
        return (desiredKeyCode, desiredModifiers)
    }

    public var activeShortcut: (keyCode: UInt32, modifiers: UInt32)? {
        lock.lock()
        defer { lock.unlock() }
        guard hotKeyRef != nil, let keyCode = registeredKeyCode, let modifiers = registeredModifiers else {
            return nil
        }
        return (keyCode, modifiers)
    }

    public func register(
        keyCode: UInt32,
        modifiers: UInt32,
        enabled: Bool = true,
        handler: (@Sendable () -> Void)? = nil
    ) {
        lock.lock()
        desiredKeyCode = keyCode
        desiredModifiers = modifiers & AppSettings.supportedHotkeyModifierMask
        desiredEnabled = enabled
        if let handler {
            muteHandler = handler
        } else if !enabled {
            muteHandler = nil
        }
        lock.unlock()

        runOnMain { [weak self] in
            self?.syncRegistrationOnMain()
        }
    }

    public func registerMuteToggle(enabled: Bool, handler: @escaping @Sendable () -> Void) {
        let settings = AppSettings.shared
        register(
            keyCode: settings.hotkeyKeyCode,
            modifiers: settings.hotkeyModifiers,
            enabled: enabled,
            handler: handler
        )
    }

    public func setRecordingPaused(_ paused: Bool) {
        lock.lock()
        guard pausedForRecording != paused else {
            lock.unlock()
            return
        }
        pausedForRecording = paused
        lock.unlock()

        runOnMain { [weak self] in
            self?.syncRegistrationOnMain()
        }
    }

    public func unregister() {
        lock.lock()
        desiredEnabled = false
        pausedForRecording = false
        muteHandler = nil
        lock.unlock()

        runOnMain { [weak self] in
            self?.unregisterOnMain()
        }
    }

    private func runOnMain(_ work: @escaping @Sendable () -> Void) {
        if Thread.isMainThread {
            work()
        } else {
            DispatchQueue.main.async(execute: work)
        }
    }

    private func syncRegistrationOnMain() {
        lock.lock()
        let shouldEnable = desiredEnabled && !pausedForRecording
        let targetKeyCode = desiredKeyCode
        let targetModifiers = desiredModifiers
        let currentKeyCode = registeredKeyCode
        let currentModifiers = registeredModifiers
        let hasRef = hotKeyRef != nil
        lock.unlock()

        guard shouldEnable else {
            if !desiredEnabled {
                unregisterOnMain()
            } else {
                unregisterHotKeyOnlyOnMain()
            }
            return
        }

        if let inputError = Self.validateInputs(keyCode: targetKeyCode, modifiers: targetModifiers) {
            unregisterHotKeyOnlyOnMain()
            publishRegistrationError(inputError.message)
            return
        }

        if hasRef && currentKeyCode == targetKeyCode && currentModifiers == targetModifiers {
            publishRegistrationError(nil)
            return
        }

        // Unregister any previous shortcut cleanly before registering the replacement.
        unregisterHotKeyOnlyOnMain()
        installEventHandlerIfNeeded()

        let hotKeyID = EventHotKeyID(signature: Self.hotKeySignature, id: Self.muteHotKeyID)
        var newRef: EventHotKeyRef?
        let status = RegisterEventHotKey(
            targetKeyCode,
            targetModifiers,
            hotKeyID,
            GetApplicationEventTarget(),
            0,
            &newRef
        )

        let label = AppSettings.hotkeyDisplayString(keyCode: targetKeyCode, modifiers: targetModifiers)
        if status == noErr, let ref = newRef {
            lock.lock()
            hotKeyRef = ref
            registeredKeyCode = targetKeyCode
            registeredModifiers = targetModifiers
            lock.unlock()
            publishRegistrationError(nil)
        } else if status == OSStatus(eventHotKeyExistsErr) {
            publishRegistrationError("\(label) conflicts with another app’s shortcut.")
        } else {
            publishRegistrationError("\(label) hotkey unavailable (error \(status)).")
        }
    }

    private func installEventHandlerIfNeeded() {
        lock.lock()
        let alreadyInstalled = eventHandlerRef != nil
        lock.unlock()
        guard !alreadyInstalled else { return }

        var eventType = EventTypeSpec(
            eventClass: OSType(kEventClassKeyboard),
            eventKind: UInt32(kEventHotKeyPressed)
        )

        var newHandlerRef: EventHandlerRef?
        let userData = Unmanaged.passUnretained(self).toOpaque()

        let status = InstallEventHandler(
            GetApplicationEventTarget(),
            { _, event, userData -> OSStatus in
                guard let event = event, let userData = userData else {
                    return noErr
                }

                var pressedID = EventHotKeyID()
                let paramStatus = GetEventParameter(
                    event,
                    EventParamName(kEventParamDirectObject),
                    EventParamType(typeEventHotKeyID),
                    nil,
                    MemoryLayout<EventHotKeyID>.size,
                    nil,
                    &pressedID
                )

                guard paramStatus == noErr,
                      pressedID.signature == GlobalHotkey.hotKeySignature,
                      pressedID.id == GlobalHotkey.muteHotKeyID else {
                    return OSStatus(eventNotHandledErr)
                }

                let hotkey = Unmanaged<GlobalHotkey>.fromOpaque(userData).takeUnretainedValue()
                hotkey.invokeHandler()
                return noErr
            },
            1,
            &eventType,
            userData,
            &newHandlerRef
        )

        if status == noErr, let ref = newHandlerRef {
            lock.lock()
            eventHandlerRef = ref
            lock.unlock()
        } else {
            publishRegistrationError("Could not register hotkey listener (error \(status)).")
        }
    }

    private func unregisterHotKeyOnlyOnMain() {
        lock.lock()
        let currentHotKey = hotKeyRef
        hotKeyRef = nil
        registeredKeyCode = nil
        registeredModifiers = nil
        lock.unlock()

        if let ref = currentHotKey {
            UnregisterEventHotKey(ref)
        }
    }

    private func unregisterOnMain() {
        lock.lock()
        let currentHotKey = hotKeyRef
        let currentHandler = eventHandlerRef
        hotKeyRef = nil
        eventHandlerRef = nil
        registeredKeyCode = nil
        registeredModifiers = nil
        lock.unlock()

        if let ref = currentHotKey {
            UnregisterEventHotKey(ref)
        }
        if let ref = currentHandler {
            RemoveEventHandler(ref)
        }
        publishRegistrationError(nil)
    }

    private func publishRegistrationError(_ message: String?) {
        runOnMain { [weak self] in
            guard let self else { return }
            if self.registrationError != message {
                self.registrationError = message
            }
        }
    }

    private func invokeHandler() {
        lock.lock()
        let handler = muteHandler
        lock.unlock()
        handler?()
    }
}
