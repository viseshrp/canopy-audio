import Foundation
import IOBluetooth
import CoreBluetooth
import CoreAudio
import AudioToolbox
import AppKit
import Darwin

private let mdrUuidBytes: [UInt8] = [
    0x96, 0xcc, 0x20, 0x3e, 0x50, 0x68, 0x46, 0xad,
    0xb3, 0x2d, 0xe3, 0x16, 0xf5, 0xe0, 0x69, 0xba
]

private let mainLoopLock = NSLock()
private var mainLoopRunning = false
private var mainLoopStopRequested = false

private func isMainRunLoopActive() -> Bool {
    mainLoopLock.lock()
    let active = mainLoopRunning
    mainLoopLock.unlock()
    return active || Thread.isMainThread
}

@_cdecl("canopy_bt_run_main_runloop")
public func canopyBtRunMainRunloop() {
    mainLoopLock.lock()
    if mainLoopStopRequested {
        mainLoopStopRequested = false
        mainLoopLock.unlock()
        return
    }
    mainLoopRunning = true
    mainLoopLock.unlock()

    let keepAlivePort = Port()
    RunLoop.main.add(keepAlivePort, forMode: .default)
    CFRunLoopRun()
    RunLoop.main.remove(keepAlivePort, forMode: .default)

    mainLoopLock.lock()
    mainLoopRunning = false
    mainLoopStopRequested = false
    mainLoopLock.unlock()
}

@_cdecl("canopy_bt_stop_main_runloop")
public func canopyBtStopMainRunloop() {
    mainLoopLock.lock()
    mainLoopStopRequested = true
    let running = mainLoopRunning
    mainLoopLock.unlock()

    if running {
        let mainRl = CFRunLoopGetMain()
        CFRunLoopPerformBlock(mainRl, CFRunLoopMode.defaultMode.rawValue) {
            CFRunLoopStop(mainRl)
        }
        CFRunLoopWakeUp(mainRl)
    }
}

private final class RfcommBridgeSession: NSObject, IOBluetoothRFCOMMChannelDelegate {
    let device: IOBluetoothDevice
    var channel: IOBluetoothRFCOMMChannel?
    let onRx: @convention(c) (UnsafeMutableRawPointer?, UnsafePointer<UInt8>?, Int) -> Void
    let onClose: @convention(c) (UnsafeMutableRawPointer?) -> Void
    let ctx: UnsafeMutableRawPointer?

    private let lock = NSLock()
    private let openSem = DispatchSemaphore(value: 0)
    private var openSignaled = false
    private var openOk = false
    private var openStatus: IOReturn = kIOReturnTimeout
    private var openAborted = false
    private var closed = false
    private var ctxOwnedBySession = false

    init(
        device: IOBluetoothDevice,
        onRx: @escaping @convention(c) (UnsafeMutableRawPointer?, UnsafePointer<UInt8>?, Int) -> Void,
        onClose: @escaping @convention(c) (UnsafeMutableRawPointer?) -> Void,
        ctx: UnsafeMutableRawPointer?
    ) {
        self.device = device
        self.onRx = onRx
        self.onClose = onClose
        self.ctx = ctx
        super.init()
    }

    func setPendingChannel(_ ch: IOBluetoothRFCOMMChannel?) {
        lock.lock()
        channel = ch
        lock.unlock()
    }

    func completeOpen(status: IOReturn) {
        lock.lock()
        let aborted = openAborted
        if !openSignaled {
            openSignaled = true
            openStatus = status
            openOk = (!aborted && status == kIOReturnSuccess)
            openSem.signal()
        }
        let shouldCleanup = aborted || status != kIOReturnSuccess
        let ch = shouldCleanup ? channel : nil
        if shouldCleanup {
            channel = nil
        }
        lock.unlock()

        if shouldCleanup, let ch = ch {
            ch.setDelegate(nil)
            ch.close()
        }
    }

    func waitForOpen(timeoutSeconds: Int) -> (Bool, IOReturn) {
        if Thread.isMainThread {
            let deadline = Date(timeIntervalSinceNow: TimeInterval(timeoutSeconds))
            while openSem.wait(timeout: .now()) != .success && Date() < deadline {
                RunLoop.main.run(mode: .default, before: Date(timeIntervalSinceNow: 0.05))
            }
        } else {
            _ = openSem.wait(timeout: .now() + .seconds(timeoutSeconds))
        }
        lock.lock()
        let ok = openOk && !closed
        let st = openStatus
        if !ok {
            openAborted = true
        }
        let chToClose = !ok ? channel : nil
        if !ok {
            channel = nil
        }
        lock.unlock()

        if !ok, let ch = chToClose {
            if Thread.isMainThread {
                ch.setDelegate(nil)
                ch.close()
            } else {
                let closeSem = DispatchSemaphore(value: 0)
                DispatchQueue.main.async {
                    ch.setDelegate(nil)
                    ch.close()
                    closeSem.signal()
                }
                _ = closeSem.wait(timeout: .now() + .seconds(2))
            }
        }
        return (ok, st)
    }

    func adoptContextOwnership() -> Bool {
        lock.lock()
        defer { lock.unlock() }
        if closed || !openOk || channel == nil {
            return false
        }
        ctxOwnedBySession = true
        return true
    }

    @objc func rfcommChannelOpenComplete(_ rfcommChannel: IOBluetoothRFCOMMChannel!, status error: IOReturn) {
        completeOpen(status: error)
    }

    @objc func rfcommChannelData(_ rfcommChannel: IOBluetoothRFCOMMChannel!, data dataPointer: UnsafeMutableRawPointer!, length dataLength: Int) {
        guard dataLength > 0, let ptr = dataPointer else { return }
        lock.lock()
        let active = !closed && openOk
        lock.unlock()
        if !active { return }
        let bytes = ptr.assumingMemoryBound(to: UInt8.self)
        onRx(ctx, bytes, dataLength)
    }

    @objc func rfcommChannelClosed(_ rfcommChannel: IOBluetoothRFCOMMChannel!) {
        finishClose()
    }

    func write(bytes: Data) -> Int32 {
        lock.lock()
        let ch = closed ? nil : channel
        lock.unlock()
        guard let ch = ch else { return -1 }

        var result: IOReturn = kIOReturnError
        let work = {
            bytes.withUnsafeBytes { rawBuf in
                if let base = rawBuf.baseAddress {
                    result = ch.writeSync(UnsafeMutableRawPointer(mutating: base), length: UInt16(bytes.count))
                }
            }
        }
        if Thread.isMainThread {
            work()
        } else {
            let sem = DispatchSemaphore(value: 0)
            DispatchQueue.main.async {
                work()
                sem.signal()
            }
            if sem.wait(timeout: .now() + .seconds(3)) == .timedOut {
                return -1
            }
        }
        return result == kIOReturnSuccess ? 0 : -1
    }

    func finishClose(waitForMain: Bool = false) {
        lock.lock()
        if closed {
            lock.unlock()
            return
        }
        closed = true
        let ch = channel
        channel = nil
        let shouldNotifyClose = ctxOwnedBySession
        if !openSignaled {
            openSignaled = true
            openOk = false
            openStatus = kIOReturnAborted
            openSem.signal()
        }
        lock.unlock()

        let cleanup = {
            ch?.setDelegate(nil)
            ch?.close()
            if shouldNotifyClose {
                self.onClose(self.ctx)
            }
        }
        if Thread.isMainThread {
            cleanup()
        } else if waitForMain && isMainRunLoopActive() {
            let sem = DispatchSemaphore(value: 0)
            DispatchQueue.main.async {
                cleanup()
                sem.signal()
            }
            _ = sem.wait(timeout: .now() + .seconds(2))
        } else {
            DispatchQueue.main.async(execute: cleanup)
        }
    }
}

private func findMdrChannelId(device: IOBluetoothDevice, allowSdpQuery: Bool = false) -> BluetoothRFCOMMChannelID? {
    let targetUuid = IOBluetoothSDPUUID(bytes: mdrUuidBytes, length: mdrUuidBytes.count)
    if let record = device.getServiceRecord(for: targetUuid) {
        var chId: BluetoothRFCOMMChannelID = 0
        if record.getRFCOMMChannelID(&chId) == kIOReturnSuccess {
            return chId
        }
    }
    if allowSdpQuery {
        _ = device.performSDPQuery(nil)
        if let record = device.getServiceRecord(for: targetUuid) {
            var chId: BluetoothRFCOMMChannelID = 0
            if record.getRFCOMMChannelID(&chId) == kIOReturnSuccess {
                return chId
            }
        }
    }
    return nil
}

private func findPairedDevice(matching mac: String) -> IOBluetoothDevice? {
    let normalized = mac.replacingOccurrences(of: ":", with: "-").lowercased()
    if let paired = IOBluetoothDevice.pairedDevices() as? [IOBluetoothDevice] {
        for dev in paired {
            if let addr = dev.addressString?.replacingOccurrences(of: ":", with: "-").lowercased(),
               addr == normalized {
                return dev
            }
        }
    }
    return IOBluetoothDevice(addressString: normalized)
}

private func setOutError(_ outError: UnsafeMutablePointer<UnsafeMutablePointer<CChar>?>?, _ message: String) {
    guard let outError = outError else { return }
    outError.pointee = strdup(message)
}

@_cdecl("canopy_bt_free_string")
public func canopyBtFreeString(_ ptr: UnsafeMutablePointer<CChar>?) {
    if let ptr = ptr {
        free(ptr)
    }
}

@_cdecl("canopy_bt_list_paired_json")
public func canopyBtListPairedJson() -> UnsafeMutablePointer<CChar>? {
    let devices = (IOBluetoothDevice.pairedDevices() as? [IOBluetoothDevice]) ?? []
    var items: [[String: Any]] = []
    for dev in devices {
        let mac = (dev.addressString ?? "").replacingOccurrences(of: "-", with: ":").uppercased()
        let name = dev.name ?? mac
        let connected = dev.isConnected()
        let ch = findMdrChannelId(device: dev, allowSdpQuery: false)
        var dict: [String: Any] = [
            "macAddress": mac,
            "name": name,
            "connected": connected,
            "hasMdrService": ch != nil
        ]
        if let ch = ch {
            dict["rfcommChannel"] = Int(ch)
        } else {
            dict["rfcommChannel"] = NSNull()
        }
        items.append(dict)
    }
    guard let data = try? JSONSerialization.data(withJSONObject: items, options: []),
          let str = String(data: data, encoding: .utf8) else {
        return nil
    }
    return strdup(str)
}

@_cdecl("canopy_bt_connect")
public func canopyBtConnect(
    _ macCStr: UnsafePointer<CChar>?,
    _ onRx: @escaping @convention(c) (UnsafeMutableRawPointer?, UnsafePointer<UInt8>?, Int) -> Void,
    _ onClose: @escaping @convention(c) (UnsafeMutableRawPointer?) -> Void,
    _ ctx: UnsafeMutableRawPointer?,
    _ outError: UnsafeMutablePointer<UnsafeMutablePointer<CChar>?>?
) -> UnsafeMutableRawPointer? {
    guard let macCStr = macCStr else {
        setOutError(outError, "missing Bluetooth MAC address")
        return nil
    }
    guard isMainRunLoopActive() else {
        setOutError(outError, "macOS main CFRunLoop is not active")
        return nil
    }
    let mac = String(cString: macCStr)
    guard let device = findPairedDevice(matching: mac) else {
        setOutError(outError, "paired IOBluetoothDevice not found for \(mac)")
        return nil
    }

    let channelId = findMdrChannelId(device: device, allowSdpQuery: true) ?? 9
    let session = RfcommBridgeSession(device: device, onRx: onRx, onClose: onClose, ctx: ctx)

    let initiateOpen = {
        var ch: IOBluetoothRFCOMMChannel?
        let status = device.openRFCOMMChannelAsync(&ch, withChannelID: channelId, delegate: session)
        session.setPendingChannel(ch)
        if status != kIOReturnSuccess {
            session.completeOpen(status: status)
        } else if let opened = ch, opened.isOpen() {
            session.completeOpen(status: kIOReturnSuccess)
        }
    }

    if Thread.isMainThread {
        initiateOpen()
    } else {
        DispatchQueue.main.async(execute: initiateOpen)
    }

    let (ok, status) = session.waitForOpen(timeoutSeconds: 8)
    guard ok, session.adoptContextOwnership() else {
        let hexStatus = String(format: "0x%08x", UInt32(bitPattern: status))
        if status == kIOReturnTimeout {
            setOutError(outError, "timed out waiting for IOBluetooth RFCOMM channel \(channelId) open")
        } else {
            setOutError(outError, "IOBluetooth RFCOMM channel \(channelId) open failed (status=\(hexStatus))")
        }
        return nil
    }

    return Unmanaged.passRetained(session).toOpaque()
}

@_cdecl("canopy_bt_write")
public func canopyBtWrite(
    _ handle: UnsafeMutableRawPointer?,
    _ data: UnsafePointer<UInt8>?,
    _ len: Int
) -> Int32 {
    guard let handle = handle, let data = data, len > 0 else { return -1 }
    let session = Unmanaged<RfcommBridgeSession>.fromOpaque(handle).takeUnretainedValue()
    return session.write(bytes: Data(bytes: data, count: len))
}

@_cdecl("canopy_bt_close")
public func canopyBtClose(_ handle: UnsafeMutableRawPointer?) {
    guard let handle = handle else { return }
    let session = Unmanaged<RfcommBridgeSession>.fromOpaque(handle).takeRetainedValue()
    session.finishClose(waitForMain: true)
}

@_cdecl("canopy_os_computer_name")
public func canopyOsComputerName() -> UnsafeMutablePointer<CChar>? {
    let name = Host.current().localizedName ?? ProcessInfo.processInfo.hostName
    let trimmed = name.trimmingCharacters(in: .whitespacesAndNewlines)
    guard !trimmed.isEmpty else { return nil }
    return strdup(trimmed)
}

private func getAudioDeviceName(_ devId: AudioDeviceID) -> String? {
    var nameRef: Unmanaged<CFString>? = nil
    var nameSize = UInt32(MemoryLayout<Unmanaged<CFString>?>.size)
    var nameAddr = AudioObjectPropertyAddress(
        mSelector: kAudioObjectPropertyName,
        mScope: kAudioObjectPropertyScopeGlobal,
        mElement: kAudioObjectPropertyElementMain
    )
    guard AudioObjectGetPropertyData(devId, &nameAddr, 0, nil, &nameSize, &nameRef) == noErr,
          let unmanaged = nameRef else {
        return nil
    }
    return unmanaged.takeRetainedValue() as String
}

private func getAudioDeviceStreamCount(_ devId: AudioDeviceID, scope: AudioObjectPropertyScope) -> Int {
    var streamsSize: UInt32 = 0
    var streamsAddr = AudioObjectPropertyAddress(
        mSelector: kAudioDevicePropertyStreams,
        mScope: scope,
        mElement: kAudioObjectPropertyElementMain
    )
    guard AudioObjectGetPropertyDataSize(devId, &streamsAddr, 0, nil, &streamsSize) == noErr else {
        return 0
    }
    return Int(streamsSize) / MemoryLayout<AudioStreamID>.size
}

private func getAudioDeviceVolumePercent(_ devId: AudioDeviceID) -> Int? {
    var muteAddr = AudioObjectPropertyAddress(
        mSelector: kAudioDevicePropertyMute,
        mScope: kAudioObjectPropertyScopeOutput,
        mElement: kAudioObjectPropertyElementMain
    )
    if AudioObjectHasProperty(devId, &muteAddr) {
        var muted: UInt32 = 0
        var muteSize = UInt32(MemoryLayout<UInt32>.size)
        if AudioObjectGetPropertyData(devId, &muteAddr, 0, nil, &muteSize, &muted) == noErr && muted != 0 {
            return 0
        }
    }

    var volAddr = AudioObjectPropertyAddress(
        mSelector: kAudioHardwareServiceDeviceProperty_VirtualMainVolume,
        mScope: kAudioObjectPropertyScopeOutput,
        mElement: kAudioObjectPropertyElementMain
    )
    guard AudioObjectHasProperty(devId, &volAddr) else {
        return nil
    }
    var vol: Float32 = 0
    var volSize = UInt32(MemoryLayout<Float32>.size)
    guard AudioObjectGetPropertyData(devId, &volAddr, 0, nil, &volSize, &vol) == noErr else {
        return nil
    }
    let clamped = max(0.0, min(1.0, vol))
    return Int((clamped * 100.0).rounded())
}

private func setAudioDeviceVolumeScalar(_ devId: AudioDeviceID, scalar: Float32) -> Bool {
    let clamped = max(0.0, min(1.0, scalar))
    var volAddr = AudioObjectPropertyAddress(
        mSelector: kAudioHardwareServiceDeviceProperty_VirtualMainVolume,
        mScope: kAudioObjectPropertyScopeOutput,
        mElement: kAudioObjectPropertyElementMain
    )
    guard AudioObjectHasProperty(devId, &volAddr) else {
        return false
    }
    var settable: DarwinBoolean = false
    guard AudioObjectIsPropertySettable(devId, &volAddr, &settable) == noErr, settable.boolValue else {
        return false
    }

    var muteAddr = AudioObjectPropertyAddress(
        mSelector: kAudioDevicePropertyMute,
        mScope: kAudioObjectPropertyScopeOutput,
        mElement: kAudioObjectPropertyElementMain
    )
    if clamped > 0.0 && AudioObjectHasProperty(devId, &muteAddr) {
        var muteSettable: DarwinBoolean = false
        if AudioObjectIsPropertySettable(devId, &muteAddr, &muteSettable) == noErr && muteSettable.boolValue {
            var unmute: UInt32 = 0
            _ = AudioObjectSetPropertyData(devId, &muteAddr, 0, nil, UInt32(MemoryLayout<UInt32>.size), &unmute)
        }
    }

    var target = clamped
    let status = AudioObjectSetPropertyData(devId, &volAddr, 0, nil, UInt32(MemoryLayout<Float32>.size), &target)
    guard status == noErr else {
        return false
    }

    if clamped == 0.0 && AudioObjectHasProperty(devId, &muteAddr) {
        var muteSettable: DarwinBoolean = false
        if AudioObjectIsPropertySettable(devId, &muteAddr, &muteSettable) == noErr && muteSettable.boolValue {
            var mute: UInt32 = 1
            _ = AudioObjectSetPropertyData(devId, &muteAddr, 0, nil, UInt32(MemoryLayout<UInt32>.size), &mute)
        }
    }
    return true
}

private func resolveProcessDisplayName(pid: pid_t, bundleId: String) -> String {
    if pid > 0, let app = NSRunningApplication(processIdentifier: pid),
       let locName = app.localizedName, !locName.isEmpty {
        return locName
    }
    if pid > 0 {
        var nameBuf = [CChar](repeating: 0, count: 256)
        let len = proc_name(pid, &nameBuf, UInt32(nameBuf.count))
        if len > 0 {
            let procName = String(cString: nameBuf)
            if !procName.isEmpty {
                return procName
            }
        }
    }
    if !bundleId.isEmpty {
        return bundleId
    }
    return "PID \(pid)"
}

private func findActiveInputProcesses(matchingInputDevices: Set<AudioDeviceID>) -> [[String: Any]] {
    guard #available(macOS 14.2, *) else {
        return []
    }
    var prop = AudioObjectPropertyAddress(
        mSelector: kAudioHardwarePropertyProcessObjectList,
        mScope: kAudioObjectPropertyScopeGlobal,
        mElement: kAudioObjectPropertyElementMain
    )
    var dataSize: UInt32 = 0
    guard AudioObjectGetPropertyDataSize(AudioObjectID(kAudioObjectSystemObject), &prop, 0, nil, &dataSize) == noErr,
          dataSize > 0 else {
        return []
    }
    let count = Int(dataSize) / MemoryLayout<AudioObjectID>.size
    var procObjects = [AudioObjectID](repeating: 0, count: count)
    guard AudioObjectGetPropertyData(AudioObjectID(kAudioObjectSystemObject), &prop, 0, nil, &dataSize, &procObjects) == noErr else {
        return []
    }

    var exactMatches: [[String: Any]] = []
    var fallbackMatches: [[String: Any]] = []
    var seenExact = Set<pid_t>()
    var seenFallback = Set<pid_t>()

    for procObj in procObjects {
        var isRunningInput: UInt32 = 0
        var runSize = UInt32(MemoryLayout<UInt32>.size)
        var inProp = AudioObjectPropertyAddress(
            mSelector: kAudioProcessPropertyIsRunningInput,
            mScope: kAudioObjectPropertyScopeGlobal,
            mElement: kAudioObjectPropertyElementMain
        )
        guard AudioObjectGetPropertyData(procObj, &inProp, 0, nil, &runSize, &isRunningInput) == noErr,
              isRunningInput != 0 else {
            continue
        }

        var pid: pid_t = 0
        var pidSize = UInt32(MemoryLayout<pid_t>.size)
        var pidProp = AudioObjectPropertyAddress(
            mSelector: kAudioProcessPropertyPID,
            mScope: kAudioObjectPropertyScopeGlobal,
            mElement: kAudioObjectPropertyElementMain
        )
        guard AudioObjectGetPropertyData(procObj, &pidProp, 0, nil, &pidSize, &pid) == noErr, pid > 0 else {
            continue
        }

        var bundleRef: Unmanaged<CFString>? = nil
        var bSize = UInt32(MemoryLayout<Unmanaged<CFString>?>.size)
        var bProp = AudioObjectPropertyAddress(
            mSelector: kAudioProcessPropertyBundleID,
            mScope: kAudioObjectPropertyScopeGlobal,
            mElement: kAudioObjectPropertyElementMain
        )
        var bundleId = ""
        if AudioObjectGetPropertyData(procObj, &bProp, 0, nil, &bSize, &bundleRef) == noErr,
           let unmanaged = bundleRef {
            bundleId = unmanaged.takeRetainedValue() as String
        }

        var procDevices = Set<AudioDeviceID>()
        var devListSize: UInt32 = 0
        var devListProp = AudioObjectPropertyAddress(
            mSelector: kAudioProcessPropertyDevices,
            mScope: kAudioObjectPropertyScopeGlobal,
            mElement: kAudioObjectPropertyElementMain
        )
        if AudioObjectGetPropertyDataSize(procObj, &devListProp, 0, nil, &devListSize) == noErr,
           devListSize > 0 {
            let devCount = Int(devListSize) / MemoryLayout<AudioDeviceID>.size
            var ids = [AudioDeviceID](repeating: 0, count: devCount)
            if AudioObjectGetPropertyData(procObj, &devListProp, 0, nil, &devListSize, &ids) == noErr {
                procDevices = Set(ids)
            }
        }

        let displayName = resolveProcessDisplayName(pid: pid, bundleId: bundleId)
        let entry: [String: Any] = ["pid": Int(pid), "processName": displayName]

        if !matchingInputDevices.isEmpty && !procDevices.isDisjoint(with: matchingInputDevices) {
            if seenExact.insert(pid).inserted {
                exactMatches.append(entry)
            }
        } else if procDevices.isEmpty {
            if seenFallback.insert(pid).inserted {
                fallbackMatches.append(entry)
            }
        }
    }

    return exactMatches.isEmpty ? fallbackMatches : exactMatches
}

private func listCoreAudioDeviceIds() -> [AudioDeviceID] {
    var propAddr = AudioObjectPropertyAddress(
        mSelector: kAudioHardwarePropertyDevices,
        mScope: kAudioObjectPropertyScopeGlobal,
        mElement: kAudioObjectPropertyElementMain
    )
    var dataSize: UInt32 = 0
    guard AudioObjectGetPropertyDataSize(AudioObjectID(kAudioObjectSystemObject), &propAddr, 0, nil, &dataSize) == noErr,
          dataSize > 0 else {
        return []
    }
    let count = Int(dataSize) / MemoryLayout<AudioDeviceID>.size
    var deviceIds = [AudioDeviceID](repeating: 0, count: count)
    guard AudioObjectGetPropertyData(AudioObjectID(kAudioObjectSystemObject), &propAddr, 0, nil, &dataSize, &deviceIds) == noErr else {
        return []
    }
    return deviceIds
}

@_cdecl("canopy_coreaudio_set_volume")
public func canopyCoreAudioSetVolume(_ hintCStr: UnsafePointer<CChar>?, _ scalar: Float) -> Int32 {
    let hint = hintCStr.map { String(cString: $0).lowercased() } ?? ""
    guard !hint.isEmpty else { return 0 }

    for devId in listCoreAudioDeviceIds() {
        guard let name = getAudioDeviceName(devId),
              name.lowercased().contains(hint),
              getAudioDeviceStreamCount(devId, scope: kAudioObjectPropertyScopeOutput) > 0 else {
            continue
        }
        if setAudioDeviceVolumeScalar(devId, scalar: scalar) {
            return 1
        }
    }
    return 0
}

@_cdecl("canopy_coreaudio_guard_json")
public func canopyCoreAudioGuardJson(_ hintCStr: UnsafePointer<CChar>?) -> UnsafeMutablePointer<CChar>? {
    let hint = hintCStr.map { String(cString: $0).lowercased() } ?? ""

    var endpointName: String? = nil
    var sampleRate: Int? = nil
    var volumePercent: Int? = nil
    var outputInHfpRate = false
    var inputRunning = false
    var runningInputDevices = Set<AudioDeviceID>()

    if !hint.isEmpty {
        for devId in listCoreAudioDeviceIds() {
            guard let name = getAudioDeviceName(devId),
                  name.lowercased().contains(hint) else {
                continue
            }

            let outStreams = getAudioDeviceStreamCount(devId, scope: kAudioObjectPropertyScopeOutput)
            let inStreams = getAudioDeviceStreamCount(devId, scope: kAudioObjectPropertyScopeInput)

            if outStreams > 0 {
                endpointName = name
                var sr: Float64 = 0
                var srSize = UInt32(MemoryLayout<Float64>.size)
                var srAddr = AudioObjectPropertyAddress(
                    mSelector: kAudioDevicePropertyNominalSampleRate,
                    mScope: kAudioObjectPropertyScopeGlobal,
                    mElement: kAudioObjectPropertyElementMain
                )
                if AudioObjectGetPropertyData(devId, &srAddr, 0, nil, &srSize, &sr) == noErr && sr > 0 {
                    sampleRate = Int(sr)
                    if sr <= 16000.0 {
                        outputInHfpRate = true
                    }
                }
                if let vol = getAudioDeviceVolumePercent(devId) {
                    volumePercent = vol
                }
            }

            if inStreams > 0 {
                var running: UInt32 = 0
                var runSize = UInt32(MemoryLayout<UInt32>.size)
                var runAddr = AudioObjectPropertyAddress(
                    mSelector: kAudioDevicePropertyDeviceIsRunningSomewhere,
                    mScope: kAudioObjectPropertyScopeGlobal,
                    mElement: kAudioObjectPropertyElementMain
                )
                if AudioObjectGetPropertyData(devId, &runAddr, 0, nil, &runSize, &running) == noErr && running != 0 {
                    inputRunning = true
                    runningInputDevices.insert(devId)
                }
            }
        }
    }

    let hfpActive = inputRunning || outputInHfpRate
    var captureProcs: [[String: Any]] = []
    if hfpActive {
        captureProcs = findActiveInputProcesses(matchingInputDevices: runningInputDevices)
        if captureProcs.isEmpty {
            captureProcs = [["pid": 0, "processName": "CoreAudio Input Active"]]
        }
    }

    let profile: String = hfpActive ? "hfp_handsfree" : (endpointName != nil ? "a2dp_stereo" : "unknown")
    let payload: [String: Any] = [
        "activeProfile": profile,
        "a2dpEndpointName": endpointName ?? NSNull(),
        "a2dpSampleRateHz": sampleRate ?? NSNull(),
        "hfpActiveCaptureProcesses": captureProcs,
        "systemVolumePercent": volumePercent ?? NSNull()
    ]
    guard let data = try? JSONSerialization.data(withJSONObject: payload, options: []),
          let str = String(data: data, encoding: .utf8) else {
        return nil
    }
    return strdup(str)
}

private final class BleProximityWatcher: NSObject, CBCentralManagerDelegate {
    typealias BleCallback = @convention(c) (UnsafeMutableRawPointer?, Int32, Int32, UnsafePointer<UInt8>?, Int) -> Void

    private let queue = DispatchQueue(label: "canopy-ble-proximity")
    private var central: CBCentralManager?
    private let callback: BleCallback
    private let ctx: UnsafeMutableRawPointer?
    private let lock = NSLock()
    private var stopped = false
    private var lastEmitNs: UInt64 = 0

    init(callback: @escaping BleCallback, ctx: UnsafeMutableRawPointer?) {
        self.callback = callback
        self.ctx = ctx
        super.init()
        self.central = CBCentralManager(
            delegate: self,
            queue: queue,
            options: [CBCentralManagerOptionShowPowerAlertKey: false]
        )
    }

    func centralManagerDidUpdateState(_ central: CBCentralManager) {
        lock.lock()
        let isStopped = stopped
        lock.unlock()
        if isStopped { return }

        if central.state == .poweredOn {
            callback(ctx, 1, Int32.min, nil, 0)
            central.scanForPeripherals(
                withServices: nil,
                options: [CBCentralManagerScanOptionAllowDuplicatesKey: true]
            )
        } else {
            callback(ctx, 0, Int32.min, nil, 0)
        }
    }

    func centralManager(
        _ central: CBCentralManager,
        didDiscover peripheral: CBPeripheral,
        advertisementData: [String: Any],
        rssi RSSI: NSNumber
    ) {
        lock.lock()
        let isStopped = stopped
        lock.unlock()
        if isStopped { return }

        guard let mfr = advertisementData[CBAdvertisementDataManufacturerDataKey] as? Data,
              mfr.count > 2 else {
            return
        }
        let companyId = UInt16(mfr[0]) | (UInt16(mfr[1]) << 8)
        guard companyId == 0x012D else { return }

        let now = DispatchTime.now().uptimeNanoseconds
        lock.lock()
        if now &- lastEmitNs < 1_000_000_000 {
            lock.unlock()
            return
        }
        lastEmitNs = now
        lock.unlock()

        let rssiVal = RSSI.intValue
        guard rssiVal < 127 && rssiVal > -127 else { return }

        let payload = mfr.subdata(in: 2..<mfr.count)
        payload.withUnsafeBytes { rawBuf in
            if let base = rawBuf.baseAddress?.assumingMemoryBound(to: UInt8.self) {
                callback(ctx, 1, Int32(rssiVal), base, payload.count)
            }
        }
    }

    func stop() {
        lock.lock()
        if stopped {
            lock.unlock()
            return
        }
        stopped = true
        lock.unlock()

        queue.sync {
            self.central?.stopScan()
            self.central?.delegate = nil
            self.central = nil
        }
    }
}

@_cdecl("canopy_ble_start_watcher")
public func canopyBleStartWatcher(
    _ callback: @escaping @convention(c) (UnsafeMutableRawPointer?, Int32, Int32, UnsafePointer<UInt8>?, Int) -> Void,
    _ ctx: UnsafeMutableRawPointer?
) -> UnsafeMutableRawPointer? {
    let watcher = BleProximityWatcher(callback: callback, ctx: ctx)
    return Unmanaged.passRetained(watcher).toOpaque()
}

@_cdecl("canopy_ble_stop_watcher")
public func canopyBleStopWatcher(_ handle: UnsafeMutableRawPointer?) {
    guard let handle = handle else { return }
    let watcher = Unmanaged<BleProximityWatcher>.fromOpaque(handle).takeRetainedValue()
    watcher.stop()
}
