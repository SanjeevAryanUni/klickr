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

/// Tilt-safe gravity baseline tracker using a 20-sample adaptive warm-up followed by a dt-normalized low-pass filter.
public struct GravityBaselineTracker: Sendable {
    public static let warmupSampleCount = 20
    public static let nominalSampleRateHz: Double = 796.0
    public static let nominalDt: TimeInterval = 1.0 / nominalSampleRateHz
    public static let steadyAlpha = 0.05
    /// Time constant tau calibrated so `1.0 - exp(-nominalDt / tau) == steadyAlpha` at ~796 Hz.
    public static let filterTau: TimeInterval = -nominalDt / log(1.0 - steadyAlpha)

    private var sampleCount: Int = 0
    private var lastTimestamp: TimeInterval?
    private var baselineX: Double = 0.0
    private var baselineY: Double = 0.0
    private var baselineZ: Double = 0.0

    public init() {}

    public mutating func reset() {
        sampleCount = 0
        lastTimestamp = nil
        baselineX = 0.0
        baselineY = 0.0
        baselineZ = 0.0
    }

    public static func normalizedSteadyAlpha(dt: TimeInterval) -> Double {
        guard dt.isFinite, dt > 0 else { return steadyAlpha }
        let clampedDt = min(dt, 1.0)
        let alpha = 1.0 - exp(-clampedDt / filterTau)
        return min(max(alpha, 0.0001), 1.0)
    }

    public mutating func update(x: Double, y: Double, z: Double, timestamp: TimeInterval? = nil) -> Double {
        sampleCount += 1

        if sampleCount == 1 {
            // Seed directly with initial orientation instead of assuming flat z = 1.0g.
            baselineX = x
            baselineY = y
            baselineZ = z
            lastTimestamp = timestamp
            return 0.0
        }

        let effectiveDt: TimeInterval
        if let ts = timestamp, let prev = lastTimestamp, ts >= prev {
            effectiveDt = ts - prev
        } else {
            effectiveDt = Self.nominalDt
        }
        if let ts = timestamp {
            lastTimestamp = ts
        }

        let dx = x - baselineX
        let dy = y - baselineY
        let dz = z - baselineZ
        let deltaMagnitude = (dx * dx + dy * dy + dz * dz).squareRoot()

        let steady = Self.normalizedSteadyAlpha(dt: effectiveDt)
        let alpha: Double
        if sampleCount <= Self.warmupSampleCount {
            alpha = max(steady, 1.0 / Double(sampleCount))
        } else {
            alpha = steady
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
    public static let maxStallRestartAttempts = 4
    /// Delay after a key-down before classifying accelerometer velocity, so the
    /// post-impact samples inside the lookahead window actually exist.
    public static let classificationDelaySeconds: TimeInterval = 0.010
    private static let uiPublishIntervalSeconds: TimeInterval = 0.08 // ~12.5 Hz

    public enum WatchdogAction: Equatable, Sendable {
        case none
        case restartAfterStall(attempt: Int, backoffSeconds: TimeInterval)
        case markUnavailable
    }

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
    private let driverStateLock = NSLock()
    private var sensorThread: Thread?
    private var sensorRunLoop: CFRunLoop?
    private var hidDevice: IOHIDDevice?
    private var watchdogSource: DispatchSourceTimer?
    private var stallRestartWorkItem: DispatchWorkItem?
    private var stallRestartAttempts: Int = 0
    private var wakeObserver: NSObjectProtocol?
    private var isRunning = false
    private var isPausedByMonitor = false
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
        lifecycleLock.lock()
        let paused = isPausedByMonitor
        lifecycleLock.unlock()
        guard !paused else { return }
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
            lifecycleLock.lock()
            let paused = isPausedByMonitor
            lifecycleLock.unlock()
            // A monitor pause (secure input / mic / excluded app) wins over the
            // settings-driven power state until the monitor clears it.
            guard !paused else { return }
            start()
        } else if !isEnabled {
            stopWithStatus(.unavailable(reason: "Paused while muted"))
        } else {
            stopWithStatus(.unavailable(reason: "Standby — using \(velocityMode.displayName)"))
        }
    }

    /// Pauses the ~800 Hz sensor while the keystroke monitor is in a paused state
    /// (secure input, mic auto-mute, excluded app, muted) and resumes it afterwards
    /// if settings still call for accelerometer mode. Idempotent.
    public func setMonitorPaused(_ paused: Bool) {
        lifecycleLock.lock()
        let changed = isPausedByMonitor != paused
        isPausedByMonitor = paused
        lifecycleLock.unlock()
        guard changed else { return }

        if paused {
            stopWithStatus(.unavailable(reason: "Paused"))
        } else {
            let snapshot = AppSettings.shared.snapshot()
            updatePowerState(isEnabled: snapshot.isEnabled, velocityMode: snapshot.velocityMode)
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
        startInternal(resetRestartAttempts: true)
    }

    private func startInternal(resetRestartAttempts: Bool) {
        lifecycleLock.lock()
        guard !isPausedByMonitor else {
            lifecycleLock.unlock()
            return
        }
        guard !isRunning else {
            lifecycleLock.unlock()
            return
        }
        stallRestartWorkItem?.cancel()
        stallRestartWorkItem = nil
        if resetRestartAttempts {
            stallRestartAttempts = 0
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

    private func stopWithStatus(_ reasonStatus: SensorStatus, resetRestartAttempts: Bool = true) {
        lifecycleLock.lock()
        isRunning = false
        sensorGeneration &+= 1
        if resetRestartAttempts {
            stallRestartAttempts = 0
        }
        let timer = watchdogSource
        watchdogSource = nil
        let restartItem = stallRestartWorkItem
        stallRestartWorkItem = nil
        let runLoop = sensorRunLoop
        sensorRunLoop = nil
        sensorThread = nil
        hidDevice = nil
        lifecycleLock.unlock()

        timer?.cancel()
        restartItem?.cancel()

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

    /// Pure window selection for peak-impact lookup around a key-down timestamp.
    public static func peakImpactWindow(
        near timestamp: TimeInterval,
        lookbackSeconds: TimeInterval = 0.012,
        lookaheadSeconds: TimeInterval = 0.005
    ) -> (lowerBound: TimeInterval, upperBound: TimeInterval) {
        (
            lowerBound: timestamp - max(0, lookbackSeconds),
            upperBound: timestamp + max(0, lookaheadSeconds)
        )
    }

    /// How long to wait after `eventTimestamp` before classifying, so samples up to
    /// the lookahead bound exist. Zero when the event is already old enough.
    public static func classificationDelay(
        eventTimestamp: TimeInterval,
        now: TimeInterval,
        targetDelaySeconds: TimeInterval = 0.010
    ) -> TimeInterval {
        guard eventTimestamp.isFinite, now.isFinite else { return max(0, targetDelaySeconds) }
        let remaining = (eventTimestamp + max(0, targetDelaySeconds)) - now
        return min(max(remaining, 0), max(0, targetDelaySeconds))
    }

    public func getPeakImpact(
        near timestamp: TimeInterval,
        lookbackSeconds: TimeInterval = 0.012,
        lookaheadSeconds: TimeInterval = 0.005
    ) -> Double {
        let window = Self.peakImpactWindow(
            near: timestamp,
            lookbackSeconds: lookbackSeconds,
            lookaheadSeconds: lookaheadSeconds
        )
        let lowerBound = window.lowerBound
        let upperBound = window.upperBound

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

    private final class HIDCallbackContext {
        unowned let reader: AccelerometerReader
        let generation: UInt64

        init(reader: AccelerometerReader, generation: UInt64) {
            self.reader = reader
            self.generation = generation
        }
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
                driverStateLock.lock()
                lifecycleLock.lock()
                let shouldWake = isRunning && sensorGeneration == generation
                lifecycleLock.unlock()
                if shouldWake {
                    Self.setSPUDriverState(accelDriver, enabled: true, reportIntervalUs: Self.targetReportIntervalUs)
                }
                driverStateLock.unlock()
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

            driverStateLock.lock()
            lifecycleLock.lock()
            let stillCurrent = isRunning && sensorGeneration == generation
            let shouldSleepAfterStop = !stillCurrent && !isRunning && accelDriver != 0
            if stillCurrent {
                hidDevice = device
            }
            lifecycleLock.unlock()

            if shouldSleepAfterStop {
                Self.setSPUDriverState(accelDriver, enabled: false, reportIntervalUs: 0)
            }
            driverStateLock.unlock()

            guard stillCurrent else {
                IOHIDDeviceClose(device, IOOptionBits(kIOHIDOptionsTypeNone))
                return
            }

            var reportBuffer = [UInt8](repeating: 0, count: 64)
            let callbackContext = HIDCallbackContext(reader: self, generation: generation)
            withExtendedLifetime(callbackContext) {
                let context = Unmanaged.passUnretained(callbackContext).toOpaque()
                reportBuffer.withUnsafeMutableBufferPointer { bufferPointer in
                    guard let baseAddress = bufferPointer.baseAddress else { return }
                    IOHIDDeviceRegisterInputReportCallback(
                        device,
                        baseAddress,
                        bufferPointer.count,
                        { context, _, _, _, _, report, reportLength in
                            guard let context = context, reportLength >= 18 else { return }
                            let ctx = Unmanaged<HIDCallbackContext>.fromOpaque(context).takeUnretainedValue()
                            ctx.reader.handleHIDReport(
                                report: report,
                                length: Int(reportLength),
                                generation: ctx.generation
                            )
                        },
                        context
                    )
                    IOHIDDeviceScheduleWithRunLoop(device, runLoop, CFRunLoopMode.commonModes.rawValue)
                    CFRunLoopRun()
                    IOHIDDeviceUnscheduleFromRunLoop(device, runLoop, CFRunLoopMode.commonModes.rawValue)
                }
            }

            // Always close this thread's device; sleep driver only if no newer session superseded us.
            IOHIDDeviceClose(device, IOOptionBits(kIOHIDOptionsTypeNone))
            driverStateLock.lock()
            lifecycleLock.lock()
            let shouldSleep = (sensorGeneration == generation || !isRunning) && accelDriver != 0
            if sensorGeneration == generation {
                hidDevice = nil
                sensorRunLoop = nil
                sensorThread = nil
            }
            lifecycleLock.unlock()
            if shouldSleep {
                Self.setSPUDriverState(accelDriver, enabled: false, reportIntervalUs: 0)
            }
            driverStateLock.unlock()
        }
    }

    private static let targetReportIntervalUs: Int = 1250 // ~800 Hz native BMI286 rate

    private func sleepSPUDriverIfCurrent(_ accelDriver: io_service_t, generation: UInt64) {
        guard accelDriver != 0 else { return }
        driverStateLock.lock()
        lifecycleLock.lock()
        let shouldSleep = sensorGeneration == generation || !isRunning
        lifecycleLock.unlock()
        if shouldSleep {
            Self.setSPUDriverState(accelDriver, enabled: false, reportIntervalUs: 0)
        }
        driverStateLock.unlock()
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

    private func handleHIDReport(report: UnsafePointer<UInt8>, length: Int, generation: UInt64) {
        guard let parsed = Self.parseSPUReport(report, length: length) else { return }
        let now = ProcessInfo.processInfo.systemUptime

        var statusToPublish: SensorStatus?
        var deltaToPublish: Double?
        var resetStallBudget = false

        // Hold lifecycleLock across the state mutation so a dying sensor thread
        // from a previous session cannot write into the new session's ring buffer.
        // Lock order here is lifecycleLock -> stateLock; no path nests the reverse.
        lifecycleLock.lock()
        guard isRunning && sensorGeneration == generation else {
            lifecycleLock.unlock()
            return
        }
        stateLock.lock()
        let deltaMagnitude = gravityTracker.update(x: parsed.x, y: parsed.y, z: parsed.z, timestamp: now)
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
                resetStallBudget = true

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
        lifecycleLock.unlock()

        if resetStallBudget {
            lifecycleLock.lock()
            if stallRestartAttempts != 0 {
                stallRestartAttempts = 0
            }
            lifecycleLock.unlock()
        }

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

    public static func evaluateWatchdogHealth(
        lastSampleTimestamp: TimeInterval,
        startedAt: TimeInterval,
        now: TimeInterval,
        currentStatus: SensorStatus,
        stallRestartAttempts: Int
    ) -> WatchdogAction {
        // Both a never-sampled sensor and a stalled active stream get the same
        // bounded restart budget with exponential backoff (1s, 2s, 4s, 8s).
        let referenceTimestamp = lastSampleTimestamp == 0.0 ? startedAt : lastSampleTimestamp
        guard now - referenceTimestamp >= noSampleTimeoutSeconds else {
            return .none
        }
        if stallRestartAttempts < maxStallRestartAttempts {
            let nextAttempt = stallRestartAttempts + 1
            let backoff = min(8.0, Double(1 << (nextAttempt - 1)))
            return .restartAfterStall(attempt: nextAttempt, backoffSeconds: backoff)
        }
        switch currentStatus {
        case .initializing, .active:
            return .markUnavailable
        case .unavailable, .permissionDenied:
            return .none
        }
    }

    private func checkSensorHealth(startedAt: TimeInterval, generation: UInt64) {
        lifecycleLock.lock()
        let isCurrent = isRunning && sensorGeneration == generation
        let attempts = stallRestartAttempts
        lifecycleLock.unlock()
        guard isCurrent else { return }

        let now = ProcessInfo.processInfo.systemUptime
        stateLock.lock()
        let lastTs = lastSampleTimestamp
        let statusSnapshot = currentStatus
        stateLock.unlock()

        let action = Self.evaluateWatchdogHealth(
            lastSampleTimestamp: lastTs,
            startedAt: startedAt,
            now: now,
            currentStatus: statusSnapshot,
            stallRestartAttempts: attempts
        )

        switch action {
        case .none:
            break
        case .markUnavailable:
            cancelWatchdog(generation: generation)
            setStatusIfChanged(.unavailable(reason: "No accelerometer samples detected"))
            publishDeltaG(0.0)
        case .restartAfterStall(let attempt, let backoffSeconds):
            let snap = AppSettings.shared.snapshot()
            guard snap.isEnabled && snap.velocityMode == .accelerometer else { return }
            stopWithStatus(.initializing, resetRestartAttempts: false)

            lifecycleLock.lock()
            let restartGen = sensorGeneration
            stallRestartAttempts = attempt
            let workItem = DispatchWorkItem { [weak self] in
                guard let self else { return }
                self.lifecycleLock.lock()
                let stillPending = self.sensorGeneration == restartGen && !self.isRunning
                self.stallRestartWorkItem = nil
                self.lifecycleLock.unlock()
                guard stillPending else { return }
                let latest = AppSettings.shared.snapshot()
                guard latest.isEnabled && latest.velocityMode == .accelerometer else { return }
                self.startInternal(resetRestartAttempts: false)
            }
            stallRestartWorkItem?.cancel()
            stallRestartWorkItem = workItem
            lifecycleLock.unlock()

            DispatchQueue.global(qos: .utility).asyncAfter(
                deadline: .now() + backoffSeconds,
                execute: workItem
            )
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
