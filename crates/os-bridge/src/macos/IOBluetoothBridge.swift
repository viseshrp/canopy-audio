import Foundation
import IOBluetooth
import CoreAudio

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

    func finishClose() {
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
        let ch = connected ? findMdrChannelId(device: dev) : nil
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
    session.finishClose()
}

@_cdecl("canopy_coreaudio_guard_json")
public func canopyCoreAudioGuardJson(_ hintCStr: UnsafePointer<CChar>?) -> UnsafeMutablePointer<CChar>? {
    let hint = hintCStr.map { String(cString: $0).lowercased() } ?? ""

    var propAddr = AudioObjectPropertyAddress(
        mSelector: kAudioHardwarePropertyDevices,
        mScope: kAudioObjectPropertyScopeGlobal,
        mElement: kAudioObjectPropertyElementMain
    )
    var dataSize: UInt32 = 0
    guard AudioObjectGetPropertyDataSize(AudioObjectID(kAudioObjectSystemObject), &propAddr, 0, nil, &dataSize) == noErr else {
        return nil
    }
    let count = Int(dataSize) / MemoryLayout<AudioDeviceID>.size
    var deviceIds = [AudioDeviceID](repeating: 0, count: count)
    guard AudioObjectGetPropertyData(AudioObjectID(kAudioObjectSystemObject), &propAddr, 0, nil, &dataSize, &deviceIds) == noErr else {
        return nil
    }

    var endpointName: String? = nil
    var sampleRate: Int? = nil
    var hfpActive = false

    for devId in deviceIds {
        var nameRef: CFString? = nil
        var nameSize = UInt32(MemoryLayout<CFString?>.size)
        var nameAddr = AudioObjectPropertyAddress(
            mSelector: kAudioObjectPropertyName,
            mScope: kAudioObjectPropertyScopeGlobal,
            mElement: kAudioObjectPropertyElementMain
        )
        guard AudioObjectGetPropertyData(devId, &nameAddr, 0, nil, &nameSize, &nameRef) == noErr,
              let name = nameRef as String? else {
            continue
        }
        let lower = name.lowercased()
        let matched = !hint.isEmpty && lower.contains(hint)
        if !matched { continue }

        var sr: Float64 = 0
        var srSize = UInt32(MemoryLayout<Float64>.size)
        var srAddr = AudioObjectPropertyAddress(
            mSelector: kAudioDevicePropertyNominalSampleRate,
            mScope: kAudioObjectPropertyScopeGlobal,
            mElement: kAudioObjectPropertyElementMain
        )
        if AudioObjectGetPropertyData(devId, &srAddr, 0, nil, &srSize, &sr) == noErr {
            sampleRate = Int(sr)
            if sr <= 16000.0 {
                hfpActive = true
            }
        }
        endpointName = name

        var running: UInt32 = 0
        var runSize = UInt32(MemoryLayout<UInt32>.size)
        var runAddr = AudioObjectPropertyAddress(
            mSelector: kAudioDevicePropertyDeviceIsRunningSomewhere,
            mScope: kAudioObjectPropertyScopeInput,
            mElement: kAudioObjectPropertyElementMain
        )
        if AudioObjectGetPropertyData(devId, &runAddr, 0, nil, &runSize, &running) == noErr && running != 0 {
            hfpActive = true
        }
    }

    let profile: String = hfpActive ? "hfp_handsfree" : (endpointName != nil ? "a2dp_stereo" : "unknown")
    let payload: [String: Any] = [
        "activeProfile": profile,
        "a2dpEndpointName": endpointName ?? NSNull(),
        "a2dpSampleRateHz": sampleRate ?? NSNull(),
        "hfpActiveCaptureProcesses": hfpActive ? [["pid": 0, "processName": "CoreAudio Input Active"]] : [],
        "systemVolumePercent": NSNull()
    ]
    guard let data = try? JSONSerialization.data(withJSONObject: payload, options: []),
          let str = String(data: data, encoding: .utf8) else {
        return nil
    }
    return strdup(str)
}
