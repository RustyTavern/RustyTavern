// SPDX-License-Identifier: AGPL-3.0-or-later

//! Wire types: paired devices.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// A device paired by QR code (OPS-12).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct Device {
    pub id: i64,
    pub name: String,
    pub created_at: i64,
    pub last_seen_at: i64,
    /// The device this request came from.
    pub current: bool,
}

/// Where another device can reach the server.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct Reach {
    /// The server only listens on this computer, so no phone can open it.
    pub loopback_only: bool,
    /// Network addresses such as `http://192.168.1.20:8800`, likeliest
    /// first. May be empty.
    pub origins: Vec<String>,
    /// The same addresses with the adapter each belongs to.
    pub addresses: Vec<ReachAddress>,
}

/// What kind of network an address is on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "lowercase")]
pub enum NetKind {
    /// A home or office network a phone can join.
    Lan,
    /// A VPN such as Tailscale: works only for a phone on it too.
    Vpn,
    /// A network inside this computer (WSL, Hyper-V, Docker). A phone
    /// cannot reach it.
    Virtual,
}

/// One address a phone could open, with the adapter it belongs to.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct ReachAddress {
    pub url: String,
    /// Such as `Wi-Fi` or `vEthernet (WSL)`, when known.
    pub interface: Option<String>,
    pub kind: NetKind,
}

/// `GET /api/devices`
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct DeviceList {
    pub devices: Vec<Device>,
    pub reach: Reach,
}

/// `POST /api/devices/pair`: a single-use code, shown once.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct PairingCode {
    pub code: String,
    pub expires_at: i64,
    /// Seconds until it expires, by the server's clock.
    pub expires_in: i64,
    pub reach: Reach,
}

/// `POST /api/auth/pair`: trades a pairing code for a signed-in device.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct ClaimPairing {
    pub code: String,
    /// What to call the device in the list.
    pub name: String,
}

/// `POST /api/devices/{id}/revoke`
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct RevokeDevice {
    pub op_id: String,
}

/// Payload of a `device` event.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct DeviceEvent {
    /// `paired` or `revoked`.
    pub op: String,
    pub id: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub name: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct ApproveEndpoint {
    pub op_id: String,
    pub url: String,
    #[serde(default)]
    pub all_users: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct RevokeEndpoint {
    pub op_id: String,
    pub origin: String,
    #[serde(default)]
    pub all_users: bool,
}

#[cfg(test)]
pub(crate) fn decls(cfg: &ts_rs::Config) -> Vec<String> {
    crate::typescript::decls![cfg; ApproveEndpoint, RevokeEndpoint, Device, NetKind, ReachAddress, Reach, DeviceList, PairingCode, ClaimPairing, RevokeDevice, DeviceEvent]
}
