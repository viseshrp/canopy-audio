use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use mdr_core::protocol::ble_beacon::{decode_ble_beacon, BLE_MANUFACTURER_COMPANY_ID};
use mdr_core::BleProximityInfo;
use tracing::{debug, warn};
use windows::Devices::Bluetooth::Advertisement::{
    BluetoothLEAdvertisementReceivedEventArgs, BluetoothLEAdvertisementWatcher,
    BluetoothLEScanningMode,
};
use windows::Foundation::{EventRegistrationToken, TypedEventHandler};
use windows::Storage::Streams::DataReader;

pub struct WinBleWatcher {
    watcher: BluetoothLEAdvertisementWatcher,
    token: EventRegistrationToken,
}

unsafe impl Send for WinBleWatcher {}
unsafe impl Sync for WinBleWatcher {}

impl WinBleWatcher {
    pub fn start(
        expected_hash_hex: Option<String>,
        on_update: Box<dyn Fn(BleProximityInfo) + Send + Sync>,
    ) -> Option<Self> {
        let watcher = match BluetoothLEAdvertisementWatcher::new() {
            Ok(w) => w,
            Err(e) => {
                debug!("WinRT BLE watcher unavailable: {e}");
                return None;
            }
        };

        let _ = watcher.SetScanningMode(BluetoothLEScanningMode::Passive);

        let expected = Arc::new(Mutex::new(expected_hash_hex));
        let callback = Arc::new(on_update);

        let handler = TypedEventHandler::<
            BluetoothLEAdvertisementWatcher,
            BluetoothLEAdvertisementReceivedEventArgs,
        >::new(move |_sender, args| {
            // Never allow any panic to unwind across the WinRT COM FFI boundary.
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let Some(args) = args.as_ref() else {
                    return;
                };
                let Ok(adv) = args.Advertisement() else {
                    return;
                };
                let Ok(mfr_list) = adv.ManufacturerData() else {
                    return;
                };
                let count = mfr_list.Size().unwrap_or(0);
                for i in 0..count {
                    let Ok(item) = mfr_list.GetAt(i) else {
                        continue;
                    };
                    if item.CompanyId().unwrap_or(0) != BLE_MANUFACTURER_COMPANY_ID {
                        continue;
                    }
                    let Ok(buf) = item.Data() else {
                        continue;
                    };
                    let Ok(reader) = DataReader::FromBuffer(&buf) else {
                        continue;
                    };
                    let len = buf.Length().unwrap_or(0) as usize;
                    let mut bytes = vec![0u8; len];
                    if reader.ReadBytes(&mut bytes).is_err() {
                        continue;
                    }
                    let Some(decoded) = decode_ble_beacon(&bytes) else {
                        continue;
                    };
                    if let Ok(guard) = expected.lock() {
                        if let Some(ref want) = *guard {
                            if !want.eq_ignore_ascii_case(&decoded.ble_hash_hex) {
                                continue;
                            }
                        }
                    }
                    let rssi = args.RawSignalStrengthInDBm().ok();
                    let now = SystemTime::now()
                        .duration_since(UNIX_EPOCH)
                        .map(|d| d.as_millis() as u64)
                        .unwrap_or(0);
                    callback(BleProximityInfo {
                        available: true,
                        rssi_dbm: rssi,
                        ble_hash_hex: Some(decoded.ble_hash_hex),
                        last_seen_epoch_ms: Some(now),
                    });
                }
            }));
            Ok(())
        });

        let token = match watcher.Received(&handler) {
            Ok(t) => t,
            Err(e) => {
                warn!("failed to subscribe to BLE advertisement events: {e}");
                return None;
            }
        };
        if let Err(e) = watcher.Start() {
            let _ = watcher.RemoveReceived(token);
            debug!("BLE watcher start declined or radio off: {e}");
            return None;
        }

        Some(Self { watcher, token })
    }
}

impl Drop for WinBleWatcher {
    fn drop(&mut self) {
        let _ = self.watcher.Stop();
        let _ = self.watcher.RemoveReceived(self.token);
    }
}
