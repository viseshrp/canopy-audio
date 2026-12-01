/// Manufacturer ID `0x012D` BLE proximity beacon decoder.
pub const BLE_MANUFACTURER_COMPANY_ID: u16 = 0x012D;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecodedBleBeacon {
    pub beacon_type: u16,
    pub proto_model: u16,
    pub series_flag: u8,
    pub color_code: u8,
    pub ble_hash_hex: String,
    pub state_flags: u8,
    pub capability_flags: u8,
    pub state_checksum: u8,
}

/// Parse a 13+ byte Manufacturer Data payload from Company ID `0x012D`.
pub fn decode_ble_beacon(mfr_data: &[u8]) -> Option<DecodedBleBeacon> {
    if mfr_data.len() < 13 {
        return None;
    }
    let beacon_type = u16::from_be_bytes([mfr_data[0], mfr_data[1]]);
    let proto_model = u16::from_be_bytes([mfr_data[2], mfr_data[3]]);
    let series_flag = mfr_data[4];
    let color_code = mfr_data[5];
    let ble_hash_hex = hex::encode(&mfr_data[6..10]);
    let state_flags = mfr_data[10];
    let capability_flags = mfr_data[11];
    let state_checksum = mfr_data[12];

    Some(DecodedBleBeacon {
        beacon_type,
        proto_model,
        series_flag,
        color_code,
        ble_hash_hex,
        state_flags,
        capability_flags,
        state_checksum,
    })
}
