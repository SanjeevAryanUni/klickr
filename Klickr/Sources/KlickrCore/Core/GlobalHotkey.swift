import Foundation
import Carbon
import Combine

/// Registers the global ⌘⇧M mute toggle hotkey via Carbon `RegisterEventHotKey`.
/// Requires no Accessibility or Input Monitoring permissions and uses zero polling.
public final class GlobalHotkey: ObservableObject, @unchecked Sendable {
    public static let shared = GlobalHotkey()

    @Published public private(set) var registrationError: String? = nil

    private static let hotKeySignature: OSType = 0x4B4C_434B // 'KLCK'
    private static let muteHotKeyID: UInt32 = 1

    private let lock = NSLock()
    private var hotKeyRef: EventHotKeyRef?
    private var eventHandlerRef: EventHandlerRef?
    private var muteHandler: (@Sendable () -> Void)?
    private var desiredEnabled = false

    private init() {}

    public func registerMuteToggle(enabled: Bool, handler: @escaping @Sendable () -> Void) {
        lock.lock()
        desiredEnabled = enabled
        muteHandler = enabled ? handler : nil
        lock.unlock()

        let apply: @Sendable () -> Void = { [weak self] in
            self?.syncRegistrationOnMain()
        }

        if Thread.isMainThread {
            apply()
        } else {
            DispatchQueue.main.async(execute: apply)
        }
    }

    public func unregister() {
        lock.lock()
        desiredEnabled = false
        muteHandler = nil
        lock.unlock()

        let apply: @Sendable () -> Void = { [weak self] in
            self?.unregisterOnMain()
        }

        if Thread.isMainThread {
            apply()
        } else {
            DispatchQueue.main.async(execute: apply)
        }
    }

    private func syncRegistrationOnMain() {
        lock.lock()
        let shouldEnable = desiredEnabled
        lock.unlock()

        guard shouldEnable else {
            unregisterOnMain()
            return
        }

        installEventHandlerIfNeeded()

        lock.lock()
        let alreadyRegistered = hotKeyRef != nil
        lock.unlock()
        guard !alreadyRegistered else { return }

        let hotKeyID = EventHotKeyID(signature: Self.hotKeySignature, id: Self.muteHotKeyID)
        var newRef: EventHotKeyRef?
        let status = RegisterEventHotKey(
            UInt32(kVK_ANSI_M),
            UInt32(cmdKey | shiftKey),
            hotKeyID,
            GetApplicationEventTarget(),
            0,
            &newRef
        )

        if status == noErr, let ref = newRef {
            lock.lock()
            hotKeyRef = ref
            lock.unlock()
            publishRegistrationError(nil)
        } else if status == OSStatus(eventHotKeyExistsErr) {
            publishRegistrationError("⌘⇧M conflicts with another app’s shortcut.")
        } else {
            publishRegistrationError("⌘⇧M hotkey unavailable (error \(status)).")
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

    private func unregisterOnMain() {
        lock.lock()
        let currentHotKey = hotKeyRef
        let currentHandler = eventHandlerRef
        hotKeyRef = nil
        eventHandlerRef = nil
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
        let apply: @Sendable () -> Void = { [weak self] in
            guard let self else { return }
            if self.registrationError != message {
                self.registrationError = message
            }
        }
        if Thread.isMainThread {
            apply()
        } else {
            DispatchQueue.main.async(execute: apply)
        }
    }

    private func invokeHandler() {
        lock.lock()
        let handler = muteHandler
        lock.unlock()
        handler?()
    }
}
