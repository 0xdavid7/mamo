//! Conservative label explanations: names are hints, not hardware discovery.

pub fn temperature(name: &str) -> &'static str {
    let name = name.to_ascii_lowercase();
    if name.starts_with("package id") {
        "CPU package: chip-level temperature, not the average of the cores."
    } else if name.starts_with("core ") || name.contains("cpu") {
        "CPU sensor: a processor/core reading; different cores can have different temperatures."
    } else if name.contains("gpu") {
        "GPU sensor: temperature reported for the graphics processor."
    } else if name.contains("iwlwifi") {
        "Intel Wi-Fi adapter temperature, not CPU temperature."
    } else if name.starts_with("pch_") {
        "Intel chipset: handles platform I/O, separate from the CPU cores."
    } else if name.contains("dell_smm") {
        "Dell firmware sensor: numbered locations are model-specific; exact component unknown."
    } else if name.contains("acpitz") {
        "Firmware ACPI thermal zone: physical sensor location is model-specific."
    } else if name.contains("nvme") {
        "NVMe SSD temperature: a storage-device sensor, not CPU temperature."
    } else if name == "composite" {
        "Often an NVMe drive's overall temperature; this label alone does not prove the device."
    } else if name.starts_with("sensor ") {
        "Vendor-specific sensor: the device/location cannot be identified from this label alone."
    } else if name.contains("battery") {
        "Battery sensor: temperature of the battery or its associated electronics."
    } else {
        "Hardware/firmware sensor: exact component is not identified by mamo."
    }
}

pub fn network(name: &str, os: &str) -> &'static str {
    if name == "tailscale0" {
        "Tailscale VPN: tunnel traffic may also be counted on Wi-Fi/Ethernet."
    } else if name == "docker0" {
        "Docker's default virtual bridge; zero traffic does not mean containers are stopped."
    } else if name.starts_with("br-") {
        "Virtual bridge, often a Docker custom network (for example, a Compose project)."
    } else if name.starts_with("utun") && os == "macos" {
        "macOS tunnel: may belong to a VPN/system service; the name alone does not identify Tailscale."
    } else if name.starts_with("bridge") && os == "macos" {
        "macOS virtual bridge: can connect virtual/shared networks; not necessarily Docker."
    } else if name.starts_with("awdl") || name.starts_with("llw") {
        "Apple peer-to-peer interface: used by features such as AirDrop/Continuity."
    } else if name.starts_with("en") && os == "macos" {
        "Mac network adapter: may be Wi-Fi or Ethernet; en0 does not always mean Wi-Fi."
    } else if name.starts_with("wl") && os == "linux" {
        "Wireless LAN (Wi-Fi): traffic through this adapter, not your maximum internet speed."
    } else if (name.starts_with("en") || name.starts_with("eth")) && os == "linux" {
        "Usually an Ethernet adapter; names can be customized by the system."
    } else if name.starts_with("tun") || name.starts_with("tap") {
        "Virtual tunnel/tap interface; often VPN traffic, but the owning app is not identified."
    } else if name.starts_with("veth") {
        "Virtual Ethernet endpoint, commonly used to connect containers."
    } else {
        "OS network interface: mamo cannot determine its purpose from the name alone."
    }
}

pub fn temperature_platform(os: &str) -> &'static str {
    if os == "macos" {
        "macOS: sensor availability/names depend on the Mac and OS; Apple Silicon may expose no supported sensors. Missing readings do not mean overheating."
    } else {
        "Linux: readings come from exposed kernel/firmware sensors. Labels and accuracy vary; implausibly low values may be unsupported readings."
    }
}

pub fn network_platform(os: &str) -> &'static str {
    if os == "macos" {
        "macOS: Docker Desktop/Podman networks usually live inside a Linux VM, so docker0/br-* may not appear on the host."
    } else {
        "Linux: Docker bridges can appear on the host. An idle bridge can still have running containers."
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn linux_interfaces() {
        assert!(network("wlo1", "linux").contains("Wi-Fi"));
        assert!(network("tailscale0", "linux").contains("Tailscale"));
        assert!(network("docker0", "linux").contains("Docker"));
        assert!(network("br-123", "linux").contains("often"));
        assert!(network("mystery0", "linux").contains("cannot determine"));
    }

    #[test]
    fn mac_labels_do_not_overclaim() {
        assert!(network("en0", "macos").contains("Wi-Fi or Ethernet"));
        assert!(network("utun3", "macos").contains("does not identify Tailscale"));
        assert!(network("bridge0", "macos").contains("not necessarily Docker"));
        assert!(network_platform("macos").contains("Linux VM"));
        assert!(temperature_platform("macos").contains("Apple Silicon"));
    }

    #[test]
    fn sensors_and_ambiguous_labels() {
        for (label, expected) in [
            ("Core 0", "CPU"),
            ("Package id 0", "CPU package"),
            ("iwlwifi_1 temp1", "Wi-Fi"),
            ("pch_cannonlake temp1", "chipset"),
            ("dell_smm temp5", "exact component unknown"),
            ("acpitz temp1", "ACPI"),
            ("Composite", "does not prove"),
            ("Sensor 1", "cannot be identified"),
            ("CPU Efficiency Core 1", "CPU"),
            ("GPU Die", "GPU"),
            ("mystery", "not identified"),
        ] {
            assert!(temperature(label).contains(expected), "{label}");
        }
    }
}
