//! Local build provenance and environment diagnostics for support reports.
use std::sync::OnceLock;

/// Reads and caches the packaged source revision when it is a 40-digit
/// hexadecimal commit identifier.
pub fn build_revision() -> Option<&'static str> {
    static REVISION: OnceLock<Option<String>> = OnceLock::new();
    REVISION
        .get_or_init(|| {
            let exe = std::env::current_exe().ok()?;
            let path = exe.parent()?.parent()?.join("source-revision.txt");
            let revision = std::fs::read_to_string(path).ok()?;
            let revision = revision.trim();
            (revision.len() == 40 && revision.bytes().all(|byte| byte.is_ascii_hexdigit()))
                .then(|| revision.to_owned())
        })
        .as_deref()
}

/// Returns a cached summary of virtualization and available logical processors.
pub fn describe() -> &'static str {
    static DESCRIPTION: OnceLock<String> = OnceLock::new();
    DESCRIPTION.get_or_init(|| {
        let (manufacturer, product) = firmware();
        let virtualization = hypervisor(&manufacturer, &product, cpu_reports_kvm());
        let cpus = std::thread::available_parallelism()
            .map(|count| count.to_string())
            .unwrap_or_else(|_| "unknown".into());
        format!(
            "Virtualization: {virtualization}\nLogical processors available to SpoolCut: {cpus}"
        )
    })
}

/// Combines firmware hints with CPU evidence; KVM evidence takes precedence
/// over Hyper-V-style firmware identification.
fn hypervisor(manufacturer: &str, product: &str, kvm: bool) -> &'static str {
    let maker = manufacturer.trim().to_ascii_lowercase();
    let model = product.trim().to_ascii_lowercase();
    if kvm
        || matches!(maker.as_str(), "qemu" | "kvm")
        || matches!(model.as_str(), "qemu" | "kvm")
        || model.starts_with("standard pc (q35 + ich9,")
        || model.starts_with("standard pc (i440fx + piix,")
    {
        "QEMU/KVM"
    } else if model == "virtualbox" {
        "VirtualBox"
    } else if maker == "vmware, inc." && model.starts_with("vmware") {
        "VMware"
    } else if maker == "microsoft corporation" && model == "virtual machine" {
        "Hyper-V"
    } else if model == "xen" {
        "Xen"
    } else {
        "Unknown"
    }
}

#[cfg(target_arch = "x86_64")]
fn cpu_reports_kvm() -> bool {
    use std::arch::x86_64::__cpuid;
    if __cpuid(1).ecx & (1 << 31) == 0 {
        return false;
    }
    // KVM can expose its own signature in a secondary leaf when Hyper-V
    // enlightenments occupy the primary hypervisor range.
    [0x4000_0000, 0x4000_0100].into_iter().any(|leaf| {
        let id = __cpuid(leaf);
        [
            id.ebx.to_le_bytes(),
            id.ecx.to_le_bytes(),
            id.edx.to_le_bytes(),
        ]
        .as_flattened()
            == b"KVMKVMKVM\0\0\0"
    })
}

#[cfg(not(target_arch = "x86_64"))]
fn cpu_reports_kvm() -> bool {
    false
}

#[cfg(target_os = "linux")]
fn firmware() -> (String, String) {
    let field =
        |name| std::fs::read_to_string(format!("/sys/class/dmi/id/{name}")).unwrap_or_default();
    (field("sys_vendor"), field("product_name"))
}

#[cfg(windows)]
fn firmware() -> (String, String) {
    use windows_sys::Win32::System::Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW};
    let wide = |text: &str| text.encode_utf16().chain(Some(0)).collect::<Vec<_>>();
    let bios = wide(r"HARDWARE\DESCRIPTION\System\BIOS");
    let field = |name| {
        let name = wide(name);
        let mut data = [0u16; 256];
        let mut bytes = std::mem::size_of_val(&data) as u32;
        // The registry API writes at most the supplied byte count and
        // returns a NUL-terminated string for REG_SZ.
        // SAFETY: The input strings are NUL-terminated UTF-16 buffers and the
        // writable data buffer and byte count remain valid for the call.
        let status = unsafe {
            RegGetValueW(
                HKEY_LOCAL_MACHINE,
                bios.as_ptr(),
                name.as_ptr(),
                RRF_RT_REG_SZ,
                std::ptr::null_mut(),
                data.as_mut_ptr().cast(),
                &mut bytes,
            )
        };
        if status != 0 {
            return String::new();
        }
        let length = data
            .iter()
            .position(|&unit| unit == 0)
            .unwrap_or(data.len());
        String::from_utf16_lossy(&data[..length])
    };
    (field("SystemManufacturer"), field("SystemProductName"))
}

#[cfg(not(any(target_os = "linux", windows)))]
fn firmware() -> (String, String) {
    (String::new(), String::new())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognizes_qemu_smbios_and_kvm_with_hyperv_enlightenments() {
        assert_eq!(hypervisor("QEMU\n", "pc-q35-9.0", false), "QEMU/KVM");
        assert_eq!(
            hypervisor("Red Hat", "Standard PC (i440FX + PIIX, 1996)", false),
            "QEMU/KVM"
        );
        assert_eq!(
            hypervisor("Microsoft Corporation", "Virtual Machine", true),
            "QEMU/KVM"
        );
        assert_eq!(
            hypervisor("Microsoft Corporation", "Virtual Machine", false),
            "Hyper-V"
        );
        assert_eq!(hypervisor("Dell", "Precision", false), "Unknown");
    }
}
