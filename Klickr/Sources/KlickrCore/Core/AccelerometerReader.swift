import Foundation
import AppKit
import Combine
import IOKit
import IOKit.hid

public enum SensorStatus: Equatable, Sendable {
    case initializing
    case active(sampleRateHz: Int)
    case unavailable(reason: String)
    case permissionDenied
}

public struct AccelerationSample: Sendable, Equatable {
    public let timestamp: TimeInterval
    public let x: Double
    public let y: Double
    public let z: Double
    public let deltaMagnitude: Double

    public init(timestamp: TimeInterval, x: Double, y: Double, z: Double, deltaMagnitude: Double) {
        self.timestamp = timestamp
        self.x = x
        self.y = y
        self.z = z
        self.deltaMagnitude = deltaMagnitude
    }
}

/// Fixed-capacity O(1) circular buffer with zero element shifting or per-append allocations.
public struct RingBuffer<Element: Sendable>: Sendable {
    public let capacity: Int
    private var storage: [Element?]
    private var writeIndex: Int = 0
    public private(set) var count: Int = 0

    public init(capacity: Int) {
        precondition(capacity > 0, "RingBuffer capacity must be positive")
        self.capacity = capacity
        self.storage = Array(repeating: nil, count: capacity)
    }

    public var isEmpty: Bool { count == 0 }

    public mutating func append(_ element: Element) {
        storage[writeIndex] = element
        writeIndex = (writeIndex + 1) % capacity
        if count < capacity {
            count += 1
        }
    }

    public mutating func removeAll() {
        for index in 0..<capacity {
            storage[index] = nil
        }
        writeIndex = 0
        count = 0
    }

    public var newest: Element? {
        guard count > 0 else { return nil }
        let idx = (writeIndex - 1 + capacity) % capacity
        return storage[idx]
    }

    /// Iterates stored elements from oldest to newest.
    public func forEach(_ body: (Element) -> Void) {
        guard count > 0 else { return }
        let start = (writeIndex - count + capacity) % capacity
        for offset in 0..<count {
            let idx = (start + offset) % capacity
            if let element = storage[idx] {
                body(element)
            }
        }
    }

    public func toArray() -> [Element] {
        var result: [Element] = []
        result.reserveCapacity(count)
        forEach { result.append($0) }
        return result
    }
}

/// Tilt-safe gravity baseline tracker using a 20-sample adaptive warm-up followed by a low-pass filter.
public struct GravityBaselineTracker: Sendable {
    public static let warmupSampleCount = 20
    public static let steadyAlpha = 0.05

    private var sampleCount: Int = 0
    private var baselineX: Double = 0.0
    private var baselineY: Double = 0.0
    private var baselineZ: Double = 0.0

    public init() {}

    public mutating func reset() {
        sampleCount = 0
        baselineX = 0.0
        baselineY = 0.0
        baselineZ = 0.0
    }

    public mutating func update(x: Double, y: Double, z: Double) -> Double {
        sampleCount += 1

        if sampleCount == 1 {
            // Seed directly with initial orientation instead of assuming flat z = 1.0g.
            baselineX = x
            baselineY = y
            baselineZ = z
            return 0.0
        }

        let dx = x - baselineX
        let dy = y - baselineY
        let dz = z - baselineZ
        let deltaMagnitude = (dx * dx + dy * dy + dz * dz).squareRoot()

        let alpha: Double
        if sampleCount <= Self.warmupSampleCount {
            alpha = max(Self.steadyAlpha, 1.0 / Double(sampleCount))
        } else {
            alpha = Self.steadyAlpha
        }

        baselineX = (1.0 - alpha) * baselineX + alpha * x
        baselineY = (1.0 - alpha) * baselineY + alpha * y
        baselineZ = (1.0 - alpha) * baselineZ + alpha * z

        return sampleMagnitude(deltaMagnitude, isWarmingUp: sampleCount <= Self.warmupSampleCount)
    }

    private func sampleMagnitude(_ delta: Double, isWarmingUp: Bool) -> Double {
        if isWarmingUp {
            return 0.0
        }
        return delta.isFinite ? delta : 0.0
    }
}

public final class AccelerometerReader: ObservableObject, @unchecked Sendable {
    public static let shared = AccelerometerReader()

    public static let bufferCapacity = 512
    public static let maxPlausibleG = 20.0
    public static let activeFreshnessSeconds: TimeInterval = 1.0
    public static let noSampleTimeoutSeconds: TimeInterval = 2.5
    private static let uiPublishIntervalSeconds: TimeInterval = 0.08 // ~12.5 Hz

    @Published public private(set) var status: SensorStatus = .initializing
    @Published public private(set) var latestDeltaG: Double = 0.0

    private let stateLock = NSLock()
    private var ringBuffer = RingBuffer<AccelerationSample>(capacity: AccelerometerReader.bufferCapacity)
    private var gravityTracker = GravityBaselineTracker()

    private var lastSampleTimestamp: TimeInterval = 0.0
    private var lastUIPublishTimestamp: TimeInterval = 0.0
    private var windowStartTimestamp: TimeInterval = 0.0
    private var windowSampleCount: Int = 0
    private var observedSampleRateHz: Int = 0
    private var currentStatus: SensorStatus = .initializing
    private var liveTelemetryEnabled: Bool = false
    private var lastDispatchedDeltaG: Double = 0.0

    private let lifecycleLock = NSLock()
    private var sensorThread: Thread?
    private var sensorRunLoop: CFRunLoop?
    private var hidDevice: IOHIDDevice?
    private var watchdogSource: DispatchSourceTimer?
    private var wakeObserver: NSObjectProtocol?
    private var isRunning = false
    private var sensorGeneration: UInt64 = 0
    private var startTimestamp: TimeInterval = 0.0
    private var pendingPeakDeltaForUI: Double = 0.0

    private init() {
        wakeObserver = NSWorkspace.shared.notificationCenter.addObserver(
            forName: NSWorkspace.didWakeNotification,
            object: nil,
            queue: .main
        ) { [weak self] _ in
            self?.handleSystemWake()
        }
        let snapshot = AppSettings.shared.snapshot()
        updatePowerState(isEnabled: snapshot.isEnabled, velocityMode: snapshot.velocityMode)
    }

    deinit {
        if let obs = wakeObserver {
            NSWorkspace.shared.notificationCenter.removeObserver(obs)
        }
    }

    /// Re-wakes the Apple Silicon SPU accelerometer driver after macOS sleep/wake when enabled.
    public func handleSystemWake() {
        let snapshot = AppSettings.shared.snapshot()
        guard snapshot.isEnabled && snapshot.velocityMode == .accelerometer else { return }
        stopWithStatus(.initializing)
        start()
    }

    /// Enables or suppresses throttled main-thread `latestDeltaG` publishing (e.g., while popover is open).
    public func setLiveTelemetryEnabled(_ enabled: Bool) {
        stateLock.lock()
        liveTelemetryEnabled = enabled
        pendingPeakDeltaForUI = 0.0
        stateLock.unlock()
        if !enabled {
            publishDeltaG(0.0)
        }
    }

    /// Starts or pauses SPU accelerometer sampling based on global enable state and selected velocity mode.
    public func updatePowerState(isEnabled: Bool, velocityMode: VelocityMode) {
        if isEnabled && velocityMode == .accelerometer {
            start()
        } else if !isEnabled {
            stopWithStatus(.unavailable(reason: "Paused while muted"))
        } else {
            stopWithStatus(.unavailable(reason: "Standby — using \(velocityMode.displayName)"))
        }
    }

    public var isHardwareSensorActive: Bool {
        stateLock.lock()
        let statusSnapshot = currentStatus
        let lastTs = lastSampleTimestamp
        stateLock.unlock()

        guard case .active = statusSnapshot, lastTs > 0 else { return false }
        let age = ProcessInfo.processInfo.systemUptime - lastTs
        return age >= 0 && age <= Self.activeFreshnessSeconds
    }

    public func start() {
        lifecycleLock.lock()
        guard !isRunning else {
            lifecycleLock.unlock()
            return
        }
        isRunning = true
        sensorGeneration &+= 1
        let generation = sensorGeneration
        let startedAt = ProcessInfo.processInfo.systemUptime
        startTimestamp = startedAt
        lifecycleLock.unlock()

        stateLock.lock()
        ringBuffer.removeAll()
        gravityTracker.reset()
        lastSampleTimestamp = 0.0
        lastUIPublishTimestamp = 0.0
        windowStartTimestamp = 0.0
        windowSampleCount = 0
        observedSampleRateHz = 0
        pendingPeakDeltaForUI = 0.0
        currentStatus = .initializing
        stateLock.unlock()
        publishStatus(.initializing)
        publishDeltaG(0.0)

        let thread = Thread { [weak self] in
            self?.runSensorLoop(generation: generation)
        }
        thread.name = "com.klickr.accelerometer"
        thread.qualityOfService = .userInteractive

        lifecycleLock.lock()
        guard isRunning && sensorGeneration == generation else {
            lifecycleLock.unlock()
            return
        }
        sensorThread = thread
        lifecycleLock.unlock()
        thread.start()

        startWatchdog(startedAt: startedAt, generation: generation)
    }

    public func stop() {
        stopWithStatus(.unavailable(reason: "Sensor stopped"))
    }

    private func stopWithStatus(_ reasonStatus: SensorStatus) {
        lifecycleLock.lock()
        isRunning = false
        sensorGeneration &+= 1
        let timer = watchdogSource
        watchdogSource = nil
        let runLoop = sensorRunLoop
        sensorRunLoop = nil
        sensorThread = nil
        hidDevice = nil
        lifecycleLock.unlock()

        timer?.cancel()

        if let runLoop = runLoop {
            CFRunLoopPerformBlock(runLoop, CFRunLoopMode.commonModes.rawValue) {
                CFRunLoopStop(runLoop)
            }
            CFRunLoopWakeUp(runLoop)
        }

        stateLock.lock()
        lastSampleTimestamp = 0.0
        pendingPeakDeltaForUI = 0.0
        let shouldUpdateStatus = currentStatus != reasonStatus
        currentStatus = reasonStatus
        stateLock.unlock()

        if shouldUpdateStatus {
            publishStatus(reasonStatus)
        }
        publishDeltaG(0.0)
    }

    public func recalibrateBaseline() {
        stateLock.lock()
        gravityTracker.reset()
        ringBuffer.removeAll()
        pendingPeakDeltaForUI = 0.0
        stateLock.unlock()
        publishDeltaG(0.0)
    }

    public func getPeakImpact(
        near timestamp: TimeInterval,
        lookbackSeconds: TimeInterval = 0.025,
        lookaheadSeconds: TimeInterval = 0.005
    ) -> Double {
        let lowerBound = timestamp - max(0, lookbackSeconds)
        let upperBound = timestamp + max(0, lookaheadSeconds)

        stateLock.lock()
        defer { stateLock.unlock() }

        var maxDelta = 0.0
        ringBuffer.forEach { sample in
            if sample.timestamp >= lowerBound && sample.timestamp <= upperBound {
                if sample.deltaMagnitude > maxDelta {
                    maxDelta = sample.deltaMagnitude
                }
            }
        }
        return maxDelta
    }

    /// Safely parses an Apple Silicon SPU accelerometer HID report (length >= 18).
    /// Returns nil when truncated, non-finite, or exceeding physical plausibility (> 20g).
    public static func parseSPUReport(
        _ report: UnsafePointer<UInt8>,
        length: Int
    ) -> (x: Double, y: Double, z: Double)? {
        guard length >= 18 else { return nil }

        let scale = 65536.0
        let rawX = readInt32LE(report, offset: 6)
        let rawY = readInt32LE(report, offset: 10)
        let rawZ = readInt32LE(report, offset: 14)

        let x = Double(rawX) / scale
        let y = Double(rawY) / scale
        let z = Double(rawZ) / scale

        guard x.isFinite, y.isFinite, z.isFinite else { return nil }
        guard abs(x) <= maxPlausibleG, abs(y) <= maxPlausibleG, abs(z) <= maxPlausibleG else {
            return nil
        }
        return (x, y, z)
    }

    private static func readInt32LE(_ ptr: UnsafePointer<UInt8>, offset: Int) -> Int32 {
        let b0 = UInt32(ptr[offset])
        let b1 = UInt32(ptr[offset + 1]) << 8
        let b2 = UInt32(ptr[offset + 2]) << 16
        let b3 = UInt32(ptr[offset + 3]) << 24
        return Int32(bitPattern: b0 | b1 | b2 | b3)
    }

    private func runSensorLoop(generation: UInt64) {
        autoreleasepool {
            guard let runLoop = CFRunLoopGetCurrent() else {
                lifecycleLock.lock()
                let isCurrent = isRunning && sensorGeneration == generation
                if isCurrent {
                    sensorThread = nil
                    isRunning = false
                }
                lifecycleLock.unlock()
                if isCurrent {
                    setStatusIfChanged(.unavailable(reason: "Failed to initialize sensor run loop"))
                    cancelWatchdog(generation: generation)
                }
                return
            }

            lifecycleLock.lock()
            guard isRunning && sensorGeneration == generation else {
                lifecycleLock.unlock()
                return
            }
            sensorRunLoop = runLoop
            lifecycleLock.unlock()

            let accelService = Self.findSPUAccelerometerService()
            guard accelService != 0 else {
                finishFailedStart(
                    generation: generation,
                    status: .unavailable(reason: "No Apple Silicon accelerometer found")
                )
                return
            }
            defer { IOObjectRelease(accelService) }

            let accelDriver = Self.findSPUAccelerometerDriver(for: accelService)
            defer {
                if accelDriver != 0 {
                    IOObjectRelease(accelDriver)
                }
            }

            if accelDriver != 0 {
                lifecycleLock.lock()
                let shouldWake = isRunning && sensorGeneration == generation
                if shouldWake {
                    Self.setSPUDriverState(accelDriver, enabled: true, reportIntervalUs: Self.targetReportIntervalUs)
                }
                lifecycleLock.unlock()
                if !shouldWake { return }
            }

            guard let device = IOHIDDeviceCreate(kCFAllocatorDefault, accelService) else {
                sleepSPUDriverIfCurrent(accelDriver, generation: generation)
                finishFailedStart(
                    generation: generation,
                    status: .unavailable(reason: "Failed to create accelerometer HID device")
                )
                return
            }

            let openResult = IOHIDDeviceOpen(device, IOOptionBits(kIOHIDOptionsTypeNone))
            guard openResult == kIOReturnSuccess else {
                sleepSPUDriverIfCurrent(accelDriver, generation: generation)
                let newStatus: SensorStatus
                if openResult == kIOReturnNotPermitted || openResult == kIOReturnNotPrivileged {
                    newStatus = .permissionDenied
                } else {
                    newStatus = .unavailable(reason: "Accelerometer unavailable (IOReturn \(openResult))")
                }
                finishFailedStart(generation: generation, status: newStatus)
                return
            }

            lifecycleLock.lock()
            let stillCurrent = isRunning && sensorGeneration == generation
            if stillCurrent {
                hidDevice = device
            } else if accelDriver != 0 && sensorGeneration == generation {
                Self.setSPUDriverState(accelDriver, enabled: false, reportIntervalUs: 0)
            }
            lifecycleLock.unlock()

            guard stillCurrent else {
                IOHIDDeviceClose(device, IOOptionBits(kIOHIDOptionsTypeNone))
                return
            }

            var reportBuffer = [UInt8](repeating: 0, count: 64)
            let context = Unmanaged.passUnretained(self).toOpaque()
            reportBuffer.withUnsafeMutableBufferPointer { bufferPointer in
                guard let baseAddress = bufferPointer.baseAddress else { return }
                IOHIDDeviceRegisterInputReportCallback(
                    device,
                    baseAddress,
                    bufferPointer.count,
                    { context, _, _, _, _, report, reportLength in
                        guard let context = context, reportLength >= 18 else { return }
                        let reader = Unmanaged<AccelerometerReader>.fromOpaque(context).takeUnretainedValue()
                        reader.handleHIDReport(report: report, length: Int(reportLength))
                    },
                    context
                )
                IOHIDDeviceScheduleWithRunLoop(device, runLoop, CFRunLoopMode.commonModes.rawValue)
                CFRunLoopRun()
                IOHIDDeviceUnscheduleFromRunLoop(device, runLoop, CFRunLoopMode.commonModes.rawValue)
            }

            // Always close this thread's device; sleep driver only if no newer session superseded us.
            IOHIDDeviceClose(device, IOOptionBits(kIOHIDOptionsTypeNone))
            lifecycleLock.lock()
            if sensorGeneration == generation {
                if accelDriver != 0 {
                    Self.setSPUDriverState(accelDriver, enabled: false, reportIntervalUs: 0)
                }
                hidDevice = nil
                sensorRunLoop = nil
                sensorThread = nil
            } else if !isRunning && accelDriver != 0 {
                Self.setSPUDriverState(accelDriver, enabled: false, reportIntervalUs: 0)
            }
            lifecycleLock.unlock()
        }
    }

    private static let targetReportIntervalUs: Int = 1250 // ~800 Hz native BMI286 rate

    private func sleepSPUDriverIfCurrent(_ accelDriver: io_service_t, generation: UInt64) {
        guard accelDriver != 0 else { return }
        lifecycleLock.lock()
        if sensorGeneration == generation || !isRunning {
            Self.setSPUDriverState(accelDriver, enabled: false, reportIntervalUs: 0)
        }
        lifecycleLock.unlock()
    }

    private func finishFailedStart(generation: UInt64, status: SensorStatus) {
        lifecycleLock.lock()
        let isCurrent = isRunning && sensorGeneration == generation
        if isCurrent {
            sensorRunLoop = nil
            sensorThread = nil
            isRunning = false
        }
        lifecycleLock.unlock()
        if isCurrent {
            setStatusIfChanged(status)
            cancelWatchdog(generation: generation)
        }
    }

    private static func findSPUAccelerometerService() -> io_service_t {
        guard let matching = IOServiceMatching("AppleSPUHIDDevice") else { return 0 }
        var iterator: io_iterator_t = 0
        guard IOServiceGetMatchingServices(kIOMainPortDefault, matching, &iterator) == kIOReturnSuccess else {
            return 0
        }
        defer { IOObjectRelease(iterator) }

        while case let service = IOIteratorNext(iterator), service != 0 {
            let usagePage = IORegistryEntryCreateCFProperty(
                service, "PrimaryUsagePage" as CFString, kCFAllocatorDefault, 0
            )?.takeRetainedValue() as? Int
            let usage = IORegistryEntryCreateCFProperty(
                service, "PrimaryUsage" as CFString, kCFAllocatorDefault, 0
            )?.takeRetainedValue() as? Int
            if usagePage == 0xFF00 && usage == 3 {
                return service
            }
            IOObjectRelease(service)
        }
        return 0
    }

    private static func findSPUAccelerometerDriver(for accelService: io_service_t) -> io_service_t {
        let accelSerial = IORegistryEntryCreateCFProperty(
            accelService, "SerialNumber" as CFString, kCFAllocatorDefault, 0
        )?.takeRetainedValue() as? String

        guard let matching = IOServiceMatching("AppleSPUHIDDriver") else { return 0 }
        var iterator: io_iterator_t = 0
        guard IOServiceGetMatchingServices(kIOMainPortDefault, matching, &iterator) == kIOReturnSuccess else {
            return 0
        }
        defer { IOObjectRelease(iterator) }

        var fallbackMatch: io_service_t = 0
        while case let driver = IOIteratorNext(iterator), driver != 0 {
            let product = IORegistryEntryCreateCFProperty(
                driver, "Product" as CFString, kCFAllocatorDefault, 0
            )?.takeRetainedValue() as? String
            let usagePage = IORegistryEntryCreateCFProperty(
                driver, "PrimaryUsagePage" as CFString, kCFAllocatorDefault, 0
            )?.takeRetainedValue() as? Int
            let usage = IORegistryEntryCreateCFProperty(
                driver, "PrimaryUsage" as CFString, kCFAllocatorDefault, 0
            )?.takeRetainedValue() as? Int
            guard product == "accel" || (usagePage == 0xFF00 && usage == 3) else {
                IOObjectRelease(driver)
                continue
            }
            let driverSerial = IORegistryEntryCreateCFProperty(
                driver, "SerialNumber" as CFString, kCFAllocatorDefault, 0
            )?.takeRetainedValue() as? String
            if let accelSerial = accelSerial, driverSerial == accelSerial {
                if fallbackMatch != 0 {
                    IOObjectRelease(fallbackMatch)
                }
                return driver
            }
            if fallbackMatch == 0 {
                fallbackMatch = driver
            } else {
                IOObjectRelease(driver)
            }
        }
        return fallbackMatch
    }

    private static func setSPUDriverState(_ driver: io_service_t, enabled: Bool, reportIntervalUs: Int) {
        let stateVal = (enabled ? 1 : 0) as CFNumber
        let intervalVal = reportIntervalUs as CFNumber
        _ = IORegistryEntrySetCFProperty(driver, "SensorPropertyReportingState" as CFString, stateVal)
        _ = IORegistryEntrySetCFProperty(driver, "SensorPropertyPowerState" as CFString, stateVal)
        _ = IORegistryEntrySetCFProperty(driver, "ReportInterval" as CFString, intervalVal)
    }

    private func handleHIDReport(report: UnsafePointer<UInt8>, length: Int) {
        guard let parsed = Self.parseSPUReport(report, length: length) else { return }
        let now = ProcessInfo.processInfo.systemUptime

        var statusToPublish: SensorStatus?
        var deltaToPublish: Double?

        stateLock.lock()
        let deltaMagnitude = gravityTracker.update(x: parsed.x, y: parsed.y, z: parsed.z)
        let sample = AccelerationSample(
            timestamp: now,
            x: parsed.x,
            y: parsed.y,
            z: parsed.z,
            deltaMagnitude: deltaMagnitude
        )
        ringBuffer.append(sample)
        lastSampleTimestamp = now

        if windowStartTimestamp == 0.0 {
            windowStartTimestamp = now
            windowSampleCount = 1
        } else {
            windowSampleCount += 1
            let elapsed = now - windowStartTimestamp
            if elapsed >= 0.5 {
                let measuredHz = max(1, Int((Double(windowSampleCount) / elapsed).rounded()))
                observedSampleRateHz = measuredHz
                windowStartTimestamp = now
                windowSampleCount = 0

                let nextStatus = SensorStatus.active(sampleRateHz: measuredHz)
                if nextStatus != currentStatus {
                    currentStatus = nextStatus
                    statusToPublish = nextStatus
                }
            } else if case .active = currentStatus {
                // Keep active status steady between rate updates.
            } else {
                let initialStatus = SensorStatus.active(sampleRateHz: max(observedSampleRateHz, 1))
                currentStatus = initialStatus
                statusToPublish = initialStatus
            }
        }

        if liveTelemetryEnabled {
            if deltaMagnitude > pendingPeakDeltaForUI {
                pendingPeakDeltaForUI = deltaMagnitude
            }
            if now - lastUIPublishTimestamp >= Self.uiPublishIntervalSeconds {
                lastUIPublishTimestamp = now
                deltaToPublish = pendingPeakDeltaForUI
                pendingPeakDeltaForUI = 0.0
            }
        }
        stateLock.unlock()

        if let nextStatus = statusToPublish {
            publishStatus(nextStatus)
        }
        if let delta = deltaToPublish {
            publishDeltaG(delta)
        }
    }

    private func startWatchdog(startedAt: TimeInterval, generation: UInt64) {
        let timer = DispatchSource.makeTimerSource(queue: DispatchQueue.global(qos: .utility))
        timer.schedule(deadline: .now() + 0.5, repeating: 0.5)
        timer.setEventHandler { [weak self] in
            self?.checkSensorHealth(startedAt: startedAt, generation: generation)
        }

        lifecycleLock.lock()
        guard isRunning && sensorGeneration == generation else {
            lifecycleLock.unlock()
            timer.cancel()
            return
        }
        watchdogSource?.cancel()
        watchdogSource = timer
        lifecycleLock.unlock()

        timer.resume()
    }

    private func cancelWatchdog(generation: UInt64) {
        lifecycleLock.lock()
        guard sensorGeneration == generation else {
            lifecycleLock.unlock()
            return
        }
        let timer = watchdogSource
        watchdogSource = nil
        lifecycleLock.unlock()
        timer?.cancel()
    }

    private func checkSensorHealth(startedAt: TimeInterval, generation: UInt64) {
        lifecycleLock.lock()
        let isCurrent = isRunning && sensorGeneration == generation
        lifecycleLock.unlock()
        guard isCurrent else { return }

        let now = ProcessInfo.processInfo.systemUptime
        stateLock.lock()
        let lastTs = lastSampleTimestamp
        let statusSnapshot = currentStatus
        stateLock.unlock()

        if lastTs == 0.0 {
            if now - startedAt >= Self.noSampleTimeoutSeconds {
                if case .initializing = statusSnapshot {
                    setStatusIfChanged(.unavailable(reason: "No accelerometer samples detected"))
                }
            }
        } else if now - lastTs >= Self.noSampleTimeoutSeconds {
            if case .active = statusSnapshot {
                setStatusIfChanged(.unavailable(reason: "No accelerometer samples detected"))
                publishDeltaG(0.0)
            }
        }
    }

    private func setStatusIfChanged(_ newStatus: SensorStatus) {
        stateLock.lock()
        let changed = currentStatus != newStatus
        if changed {
            currentStatus = newStatus
        }
        stateLock.unlock()

        if changed {
            publishStatus(newStatus)
        }
    }

    private func publishStatus(_ newStatus: SensorStatus) {
        DispatchQueue.main.async { [weak self] in
            guard let self = self else { return }
            if self.status != newStatus {
                self.status = newStatus
            }
        }
    }

    private func publishDeltaG(_ delta: Double) {
        stateLock.lock()
        if delta == 0.0 && lastDispatchedDeltaG == 0.0 {
            stateLock.unlock()
            return
        }
        lastDispatchedDeltaG = delta
        stateLock.unlock()

        DispatchQueue.main.async { [weak self] in
            guard let self = self else { return }
            self.latestDeltaG = delta
        }
    }
}
