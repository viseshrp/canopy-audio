import Foundation
import IOBluetooth
import CoreAudio

private let mdrUuidBytes: [UInt8] = [
    0x96, 0xcc, 0x20, 0x3e, 0x50, 0x68, 0x46, 0xad,
    0xb3, 0x2d, 0xe3, 0x16, 0xf5, 0xe0, 0x69, 0xba
]

private final class RfcommBridgeSession: NSObject, IOBluetoothRFCOMMChannelDelegate {
    let device: IOBluetoothDevice
    var channel: IOBluetoothRFCOMMChannel?
    let onRx: @convention(c) (UnsafeMutableRawPointer?, UnsafePointer<UInt8>?, Int) -> Void
    let onClose: @convention(c) (UnsafeMutableRawPointer?) -> Void
    let ctx: UnsafeMutableRawPointer?
    var runLoop: CFRunLoop?
    var openOk = false
    private var closed = false
    private let lock = NSLock()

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

    func rfcommChannelData(_ rfcommChannel: IOBluetoothRFCOMMChannel!, data dataPointer: UnsafeMutableRawPointer!, length dataLength: Int) {
        guard dataLength > 0, let ptr = dataPointer else { return }
        let bytes = ptr.assumingMemoryBound(to: UInt8.self)
        onRx(ctx, bytes, dataLength)
    }

    func rfcommChannelClosed(_ rfcommChannel: IOBluetoothRFCOMMChannel!) {
        finishClose()
    }

    func write(bytes: Data) -> Int32 {
        lock.lock()
        let ch = channel
        let rl = runLoop
        lock.unlock()
        guard let ch = ch, let rl = rl else { return -1 }

        var result: IOReturn = kIOReturnError
        let sem = DispatchSemaphore(value: 0)
        CFRunLoopPerformBlock(rl, CFRunLoopMode.defaultMode.rawValue) {
            bytes.withUnsafeBytes { rawBuf in
                if let base = rawBuf.baseAddress {
                    result = ch.writeSync(UnsafeMutableRawPointer(mutating: base), length: UInt16(bytes.count))
                }
            }
            sem.signal()
        }
        CFRunLoopWakeUp(rl)
        _ = sem.wait(timeout: .now() + .seconds(2))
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
        let rl = runLoop
        runLoop = nil
        lock.unlock()

        if let rl = rl {
            CFRunLoopPerformBlock(rl, CFRunLoopMode.defaultMode.rawValue) {
                ch?.close()
                CFRunLoopStop(rl)
            }
            CFRunLoopWakeUp(rl)
        } else {
            ch?.close()
        }
        onClose(ctx)
    }
}

private func findMdrChannelId(device: IOBluetoothDevice) -> BluetoothRFCOMMChannelID? {
    let targetUuid = IOBluetoothSDPUUID(bytes: mdrUuidBytes, length: mdrUuidBytes.count)
    if let record = device.getServiceRecord(for: targetUuid) {
        var chId: BluetoothRFCOMMChannelID = 0
        if record.getRFCOMMChannelID(&chId) == kIOReturnSuccess {
            return chId
        }
    }
    return nil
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
    _ ctx: UnsafeMutableRawPointer?
) -> UnsafeMutableRawPointer? {
    guard let macCStr = macCStr else { return nil }
    let mac = String(cString: macCStr)
    guard let device = IOBluetoothDevice(addressString: mac) else { return nil }

    let session = RfcommBridgeSession(device: device, onRx: onRx, onClose: onClose, ctx: ctx)
    let readySem = DispatchSemaphore(value: 0)

    let thread = Thread {
        session.runLoop = CFRunLoopGetCurrent()
        let channelId = findMdrChannelId(device: device) ?? 9
        var ch: IOBluetoothRFCOMMChannel?
        let status = device.openRFCOMMChannelSync(&ch, withChannelID: channelId, delegate: session)
        if status == kIOReturnSuccess, let opened = ch {
            session.channel = opened
            session.openOk = true
            readySem.signal()
            CFRunLoopRun()
        } else {
            readySem.signal()
        }
    }
    thread.name = "canopy-iobluetooth-runloop"
    thread.start()

    _ = readySem.wait(timeout: .now() + .seconds(8))
    guard session.openOk else {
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
