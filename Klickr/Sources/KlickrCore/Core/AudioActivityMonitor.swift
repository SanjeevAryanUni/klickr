import Foundation
import Combine
import CoreAudio

/// Read-only CoreAudio monitor that tracks whether any input device is currently active.
/// Never requests microphone permission or captures audio samples.
public final class AudioActivityMonitor: ObservableObject, @unchecked Sendable {
    public static let shared = AudioActivityMonitor()

    @Published public private(set) var isMicrophoneInUse: Bool = false

    private let queue = DispatchQueue(label: "com.klickr.audio-activity", qos: .utility)
    private let lock = NSLock()
    private var isRunning = false
    private var observedDevices: [AudioObjectID] = []
    private var systemDevicesListener: AudioObjectPropertyListenerBlock?
    private var defaultInputListener: AudioObjectPropertyListenerBlock?
    private var deviceRunningListeners: [AudioObjectID: AudioObjectPropertyListenerBlock] = [:]
    private var cachedMicInUse = false

    private static let devicesAddress = AudioObjectPropertyAddress(
        mSelector: kAudioHardwarePropertyDevices,
        mScope: kAudioObjectPropertyScopeGlobal,
        mElement: kAudioObjectPropertyElementMain
    )

    private static let defaultInputAddress = AudioObjectPropertyAddress(
        mSelector: kAudioHardwarePropertyDefaultInputDevice,
        mScope: kAudioObjectPropertyScopeGlobal,
        mElement: kAudioObjectPropertyElementMain
    )

    private static let isRunningAddress = AudioObjectPropertyAddress(
        mSelector: kAudioDevicePropertyDeviceIsRunningSomewhere,
        mScope: kAudioObjectPropertyScopeGlobal,
        mElement: kAudioObjectPropertyElementMain
    )

    private static let inputStreamConfigAddress = AudioObjectPropertyAddress(
        mSelector: kAudioDevicePropertyStreamConfiguration,
        mScope: kAudioDevicePropertyScopeInput,
        mElement: kAudioObjectPropertyElementMain
    )

    private init() {
        start()
    }

    public func start() {
        lock.lock()
        guard !isRunning else {
            lock.unlock()
            return
        }
        isRunning = true
        lock.unlock()

        queue.async { [weak self] in
            self?.setupListenersOnQueue()
        }
    }

    public func stop() {
        lock.lock()
        guard isRunning else {
            lock.unlock()
            return
        }
        isRunning = false
        lock.unlock()

        queue.async { [weak self] in
            self?.teardownListenersOnQueue()
        }
    }

    /// Re-scans CoreAudio input devices and microphone activity immediately (e.g., after sleep/wake).
    public func refreshNow() {
        queue.async { [weak self] in
            self?.refreshObservedDevicesOnQueue()
        }
    }

    private func setupListenersOnQueue() {
        lock.lock()
        let stillRunning = isRunning
        lock.unlock()
        guard stillRunning else { return }

        let systemObject = AudioObjectID(kAudioObjectSystemObject)

        let devicesBlock: AudioObjectPropertyListenerBlock = { [weak self] _, _ in
            self?.refreshObservedDevicesOnQueue()
        }
        var devicesAddr = Self.devicesAddress
        if AudioObjectAddPropertyListenerBlock(systemObject, &devicesAddr, queue, devicesBlock) == noErr {
            lock.lock()
            systemDevicesListener = devicesBlock
            lock.unlock()
        }

        let defaultInputBlock: AudioObjectPropertyListenerBlock = { [weak self] _, _ in
            self?.refreshObservedDevicesOnQueue()
        }
        var defaultInputAddr = Self.defaultInputAddress
        if AudioObjectAddPropertyListenerBlock(systemObject, &defaultInputAddr, queue, defaultInputBlock) == noErr {
            lock.lock()
            defaultInputListener = defaultInputBlock
            lock.unlock()
        }

        refreshObservedDevicesOnQueue()
    }

    private func teardownListenersOnQueue() {
        let systemObject = AudioObjectID(kAudioObjectSystemObject)

        lock.lock()
        let devicesBlock = systemDevicesListener
        let defaultBlock = defaultInputListener
        let devListeners = deviceRunningListeners
        systemDevicesListener = nil
        defaultInputListener = nil
        deviceRunningListeners.removeAll()
        observedDevices.removeAll()
        cachedMicInUse = false
        lock.unlock()

        if let block = devicesBlock {
            var addr = Self.devicesAddress
            AudioObjectRemovePropertyListenerBlock(systemObject, &addr, queue, block)
        }
        if let block = defaultBlock {
            var addr = Self.defaultInputAddress
            AudioObjectRemovePropertyListenerBlock(systemObject, &addr, queue, block)
        }

        var runningAddr = Self.isRunningAddress
        for (deviceID, block) in devListeners {
            AudioObjectRemovePropertyListenerBlock(deviceID, &runningAddr, queue, block)
        }

        publish(false)
    }

    private func refreshObservedDevicesOnQueue() {
        lock.lock()
        let stillRunning = isRunning
        let existingListeners = deviceRunningListeners
        lock.unlock()
        guard stillRunning else { return }

        let inputDevices = Self.fetchInputDeviceIDs()
        let nextSet = Set(inputDevices)
        let currentSet = Set(existingListeners.keys)

        var runningAddr = Self.isRunningAddress

        var updatedListeners = existingListeners
        for staleID in currentSet.subtracting(nextSet) {
            if let block = updatedListeners.removeValue(forKey: staleID) {
                AudioObjectRemovePropertyListenerBlock(staleID, &runningAddr, queue, block)
            }
        }

        for newID in nextSet.subtracting(currentSet) {
            let block: AudioObjectPropertyListenerBlock = { [weak self] _, _ in
                self?.evaluateMicrophoneActivityOnQueue()
            }
            if AudioObjectAddPropertyListenerBlock(newID, &runningAddr, queue, block) == noErr {
                updatedListeners[newID] = block
            }
        }

        lock.lock()
        observedDevices = inputDevices
        deviceRunningListeners = updatedListeners
        lock.unlock()

        evaluateMicrophoneActivityOnQueue()
    }

    private func evaluateMicrophoneActivityOnQueue() {
        lock.lock()
        let devices = observedDevices
        let stillRunning = isRunning
        lock.unlock()
        guard stillRunning else { return }

        var anyActive = false
        if let defaultInput = Self.fetchDefaultInputDeviceID(),
           Self.hasInputChannels(defaultInput),
           Self.isDeviceRunningSomewhere(defaultInput) {
            anyActive = true
        } else {
            for deviceID in devices where Self.isDeviceRunningSomewhere(deviceID) {
                anyActive = true
                break
            }
        }

        lock.lock()
        let changed = cachedMicInUse != anyActive
        cachedMicInUse = anyActive
        lock.unlock()

        if changed {
            publish(anyActive)
        }
    }

    private func publish(_ value: Bool) {
        DispatchQueue.main.async { [weak self] in
            guard let self = self else { return }
            if self.isMicrophoneInUse != value {
                self.isMicrophoneInUse = value
            }
        }
    }

    private static func fetchDefaultInputDeviceID() -> AudioObjectID? {
        var addr = defaultInputAddress
        var deviceID = AudioObjectID(kAudioObjectUnknown)
        var size = UInt32(MemoryLayout<AudioObjectID>.size)
        let status = AudioObjectGetPropertyData(AudioObjectID(kAudioObjectSystemObject), &addr, 0, nil, &size, &deviceID)
        guard status == noErr, deviceID != kAudioObjectUnknown else { return nil }
        return deviceID
    }

    private static func fetchInputDeviceIDs() -> [AudioObjectID] {
        var addr = devicesAddress
        var dataSize: UInt32 = 0
        let systemObject = AudioObjectID(kAudioObjectSystemObject)
        guard AudioObjectGetPropertyDataSize(systemObject, &addr, 0, nil, &dataSize) == noErr, dataSize > 0 else {
            return []
        }

        let deviceCount = Int(dataSize) / MemoryLayout<AudioObjectID>.size
        var deviceIDs = Array(repeating: AudioObjectID(kAudioObjectUnknown), count: deviceCount)
        guard AudioObjectGetPropertyData(systemObject, &addr, 0, nil, &dataSize, &deviceIDs) == noErr else {
            return []
        }

        return deviceIDs.filter { deviceID in
            deviceID != kAudioObjectUnknown && hasInputChannels(deviceID)
        }
    }

    private static func hasInputChannels(_ deviceID: AudioObjectID) -> Bool {
        var addr = inputStreamConfigAddress
        var dataSize: UInt32 = 0
        guard AudioObjectGetPropertyDataSize(deviceID, &addr, 0, nil, &dataSize) == noErr, dataSize > 0 else {
            return false
        }

        let rawBuffer = UnsafeMutableRawPointer.allocate(
            byteCount: Int(dataSize),
            alignment: MemoryLayout<AudioBufferList>.alignment
        )
        defer { rawBuffer.deallocate() }

        guard AudioObjectGetPropertyData(deviceID, &addr, 0, nil, &dataSize, rawBuffer) == noErr else {
            return false
        }

        guard Int(dataSize) >= MemoryLayout<AudioBufferList>.size,
              let headerBytes = MemoryLayout<AudioBufferList>.offset(of: \.mBuffers) else {
            return false
        }
        let bufferList = rawBuffer.assumingMemoryBound(to: AudioBufferList.self)
        let count = Int(bufferList.pointee.mNumberBuffers)
        guard count >= 0,
              count <= (Int(dataSize) - headerBytes) / MemoryLayout<AudioBuffer>.stride else {
            return false
        }
        let buffers = UnsafeMutableAudioBufferListPointer(bufferList)
        for buffer in buffers where buffer.mNumberChannels > 0 {
            return true
        }
        return false
    }

    private static func isDeviceRunningSomewhere(_ deviceID: AudioObjectID) -> Bool {
        var addr = isRunningAddress
        var isRunningValue: UInt32 = 0
        var size = UInt32(MemoryLayout<UInt32>.size)
        guard AudioObjectGetPropertyData(deviceID, &addr, 0, nil, &size, &isRunningValue) == noErr else {
            return false
        }
        return isRunningValue != 0
    }
}
