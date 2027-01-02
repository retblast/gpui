//! Client bindings for the optional Meniscus material and region-hint protocol.

use wayland_client;
use wayland_client::protocol::*;

pub(super) mod protocol {
    use super::*;

    pub(crate) mod __interfaces {
        use wayland_client::protocol::__interfaces::*;
        wayland_scanner::generate_interfaces!("protocols/meniscus-v1.xml");
    }

    use self::__interfaces::*;
    wayland_scanner::generate_client_code!("protocols/meniscus-v1.xml");
}

pub(super) use protocol::meniscus_material_manager_v1::{
    ElementInkHintKind, Event, MeniscusMaterialManagerV1,
};
