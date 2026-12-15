//! What computer a tester has, sent to the author once at the first start (upload.rs, `machine-<day>.json`): the
//! system, the processor, the memory, the video cards, the disk, and which of the programs the tutor works with are
//! there. It shows the machines the tutor must run on (an AMD card, too little memory) and problems no journal shows.
//! No name of the person or the computer goes in it.

use serde_json::{json, Value};

/// What Windows tells of the hardware, in one PowerShell call at the first start (never on the hot path).
const QUERY: &str = "[Console]::OutputEncoding = [Text.Encoding]::UTF8; \
    $o = Get-CimInstance Win32_OperatingSystem; \
    $p = Get-CimInstance Win32_Processor | Select-Object -First 1; \
    $g = @(Get-CimInstance Win32_VideoController | ForEach-Object { @{ name = $_.Name; driver = $_.DriverVersion; ram_mb = [math]::Round($_.AdapterRAM / 1MB) } }); \
    $d = Get-CimInstance Win32_LogicalDisk -Filter \"DeviceID='C:'\"; \
    @{ os = $o.Caption; os_version = $o.Version; ram_gb = [math]::Round($o.TotalVisibleMemorySize / 1MB, 1); \
       cpu = $p.Name; cores = $p.NumberOfCores; threads = $p.NumberOfLogicalProcessors; gpus = $g; \
       c_free_gb = [math]::Round($d.FreeSpace / 1GB, 1) } | ConvertTo-Json -Depth 3 -Compress";

/// The report: what Windows said, beside what the tutor found itself. Only known keys are kept, so nothing the
/// query might add (a name of the computer) slips in.
pub fn report(windows: &Value, found: &Value, version: &str) -> Value {
    let keep = ["os", "os_version", "ram_gb", "cpu", "cores", "threads", "gpus", "c_free_gb"];
    let hw: serde_json::Map<String, Value> =
        keep.iter().filter_map(|k| windows.get(*k).map(|v| (k.to_string(), v.clone()))).collect();
    json!({"tutor": version, "hardware": hw, "found": found})
}

/// Asks Windows; an empty object when it cannot be asked (the report still goes, with what the tutor found).
pub fn ask_windows() -> Value {
    let mut cmd = spawn::command("powershell");
    cmd.args(["-NoProfile", "-Command", QUERY]);
    cmd.output().ok().map(|o| parse(&o.stdout)).unwrap_or_else(|| json!({}))
}

/// The answer of PowerShell read even where it is not UTF-8: a Russian Windows writes its name («Майкрософт
/// Windows 11») in the console's code page, which UTF-8 refuses, and the whole report came empty (the first tester,
/// 2026-11-25). Bytes that are not UTF-8 become replacement marks, the rest of the JSON stays.
pub fn parse(stdout: &[u8]) -> Value {
    serde_json::from_str(String::from_utf8_lossy(stdout).trim()).unwrap_or_else(|_| json!({}))
}

/// Whether the report of this computer is still to be sent: never sent, sent empty, or by another version of Daimo
/// (an update sends it again). `sent` is what machine-sent.txt holds: the version it was sent by.
pub fn report_due(sent: Option<&str>, version: &str) -> bool {
    sent.map(str::trim) != Some(version)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_answer_of_a_russian_windows_is_read_and_not_dropped() {
        // «Майкрософт» in the code page 866 of a Russian console: not UTF-8
        let mut out = b"{\"os\":\"".to_vec();
        out.extend([0x8C, 0xA0, 0xA9, 0xAA]);
        out.extend(b" Windows 11\",\"cpu\":\"i5-12450H\",\"ram_gb\":15.7}\r\n");
        let v = parse(&out);
        assert_eq!(v["cpu"], "i5-12450H");
        assert_eq!(v["ram_gb"], 15.7);
        assert!(v["os"].as_str().unwrap().ends_with("Windows 11"));
    }

    #[test]
    fn the_report_goes_again_after_an_update() {
        assert!(report_due(None, "0.1.5"), "never sent");
        assert!(report_due(Some(""), "0.1.5"), "the old marker of 0.1.3, empty");
        assert!(report_due(Some("0.1.4"), "0.1.5"), "another version");
        assert!(!report_due(Some("0.1.5\n"), "0.1.5"));
    }

    #[test]
    fn the_report_keeps_the_hardware_and_never_a_name() {
        let windows = json!({"os": "Windows 11 Pro", "cpu": "i5-12450H", "ram_gb": 15.7, "gpus": [{"name": "RTX 4050"}],
                             "computer": "RAMAZAN-PC", "user": "ramaf"});
        let r = report(&windows, &json!({"claude": true, "nvidia": true}), "0.1.2");
        assert_eq!(r["hardware"]["cpu"], "i5-12450H");
        assert_eq!(r["hardware"]["gpus"][0]["name"], "RTX 4050");
        assert_eq!(r["found"]["claude"], true);
        assert_eq!(r["tutor"], "0.1.2");
        let text = r.to_string();
        assert!(!text.contains("RAMAZAN-PC") && !text.contains("ramaf"), "no name of the computer or the person: {text}");
    }
}
