use super::Control;
const WIFI: &str = "device/wifi/";

pub(super) fn unavailable(message: &str) -> Vec<Control> {
    vec![Control::info("device/wifi/status/radio", "Wi-Fi", message)]
}

pub(super) fn append(rows: &mut Vec<Control>) {
    if !rows.iter().any(|r| r.id.starts_with(WIFI)) {
        rows.push(Control::info(
            "device/wifi/status/radio",
            "Wi-Fi",
            "没有可用的无线开关",
        ));
    }
    append_hotspot(rows);
}

fn append_hotspot(rows: &mut Vec<Control>) {
    let (value, detail) = match platform_win32::hotspot::details() {
        Ok((on, detail)) => (Ok(i32::from(on)), detail),
        Err(reason) => (Err(reason.clone()), reason),
    };
    rows.push(Control::adjust(
        "device/wifi/hotspot",
        "移动热点",
        &detail,
        value,
        1,
        1,
    ));
}

pub(super) fn set_hotspot(on: bool) -> std::result::Result<i32, String> {
    platform_win32::hotspot::set(on).map(i32::from)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn radio_snapshot_contains_only_wifi_controls() {
        let rows = super::super::read_radios();
        assert!(!rows.is_empty());
        assert!(rows.iter().all(|c| c.id.starts_with(WIFI)));
        assert!(
            rows.iter()
                .filter(|c| c.id.contains("/status/"))
                .all(|c| c.min == c.max && !c.detail.is_empty())
        );
        assert!(
            rows.iter()
                .all(|c| !c.id.contains("nearby_") && !c.id.ends_with("/rescan"))
        );
    }
}
