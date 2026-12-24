use crate::winhttp::WinHttpClient;
use lamhah_core::http::{HttpClient, HttpRequest};
use serde_json::Value;
use std::process::Command;

pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Debug, Clone)]
pub struct ReleaseInfo {
    pub version: String,
    pub asset_name: String,
    pub download_url: String,
    pub sha256sums_url: Option<String>,
}

/// Returns the GitHub `owner/repo` slug embedded at build time via `LAMHAH_GITHUB_REPO`.
/// When built via GitHub Actions, this is populated automatically from `${{ github.repository }}`.
pub fn github_repo() -> Option<&'static str> {
    let raw = option_env!("LAMHAH_GITHUB_REPO")?.trim();
    if raw.is_empty() {
        return None;
    }
    let mut parts = raw.split('/');
    let owner = parts.next()?;
    let repo = parts.next()?;
    if parts.next().is_some() || owner.is_empty() || repo.is_empty() {
        return None;
    }
    let valid_part = |s: &str| {
        s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
    };
    if valid_part(owner) && valid_part(repo) {
        Some(raw)
    } else {
        None
    }
}

pub fn parse_semver(tag: &str) -> Option<(u32, u32, u32)> {
    let clean = tag.trim().trim_start_matches(['v', 'V']);
    let core = clean.split('-').next()?;
    let mut nums = core.split('.');
    let major = nums.next()?.parse::<u32>().ok()?;
    let minor = nums.next()?.parse::<u32>().ok()?;
    let patch = nums.next().unwrap_or("0").parse::<u32>().ok()?;
    if nums.next().is_some() {
        return None;
    }
    Some((major, minor, patch))
}

pub fn is_newer_version(latest: &str, current: &str) -> bool {
    match (parse_semver(latest), parse_semver(current)) {
        (Some(l), Some(c)) => l > c,
        _ => false,
    }
}

pub fn is_trusted_github_https_url(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("https://") else {
        return false;
    };
    if rest.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return false;
    }
    let host = rest.split('/').next().unwrap_or("");
    matches!(
        host.to_ascii_lowercase().as_str(),
        "github.com" | "api.github.com" | "objects.githubusercontent.com" | "release-assets.githubusercontent.com"
    )
}

/// Checks GitHub Releases API for a newer version of Lamhah.
/// Returns `Ok(Some(ReleaseInfo))` when a newer installer release is available,
/// or `Ok(None)` when already up to date.
pub fn check_latest_release(repo: &str) -> Result<Option<ReleaseInfo>, String> {
    let url = format!("https://api.github.com/repos/{repo}/releases/latest");
    let client = WinHttpClient::new();
    let req = HttpRequest {
        method: "GET".to_string(),
        url,
        headers: vec![("Accept".to_string(), "application/vnd.github+json".to_string())],
        body: None,
        timeout_ms: 10_000,
    };

    let resp = client.send(&req)?;
    if resp.status == 404 {
        return Ok(None);
    }
    if !(200..300).contains(&resp.status) {
        return Err(format!("تعذر الاتصال بخادم التحديثات (HTTP {})", resp.status));
    }

    let json: Value = serde_json::from_slice(&resp.body)
        .map_err(|_| "استجابة غير صالحة من خادم التحديثات".to_string())?;

    if json.get("draft").and_then(|v| v.as_bool()).unwrap_or(false)
        || json.get("prerelease").and_then(|v| v.as_bool()).unwrap_or(false)
    {
        return Ok(None);
    }

    let tag = json
        .get("tag_name")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim();
    if !is_newer_version(tag, CURRENT_VERSION) {
        return Ok(None);
    }

    let assets = json
        .get("assets")
        .and_then(|v| v.as_array())
        .ok_or_else(|| "لم يتم العثور على ملفات التحديث في الإصدار الجديد".to_string())?;

    let mut setup_asset: Option<(String, String)> = None;
    let mut sums_url: Option<String> = None;

    for asset in assets {
        let name = asset.get("name").and_then(|v| v.as_str()).unwrap_or("");
        let dl = asset
            .get("browser_download_url")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        if !is_trusted_github_https_url(dl) {
            continue;
        }
        let lower = name.to_ascii_lowercase();
        if lower == "sha256sums.txt" {
            sums_url = Some(dl.to_string());
        } else if lower.starts_with("lamhah-") && lower.ends_with("-setup.exe") {
            setup_asset = Some((name.to_string(), dl.to_string()));
        }
    }

    let Some((asset_name, download_url)) = setup_asset else {
        return Err("لم يتم العثور على ملف التثبيت في الإصدار الجديد".to_string());
    };

    Ok(Some(ReleaseInfo {
        version: tag.trim_start_matches(['v', 'V']).to_string(),
        asset_name,
        download_url,
        sha256sums_url: sums_url,
    }))
}

/// Downloads the installer, verifies its PE header and SHA-256 checksum (if `SHA256SUMS.txt` is published),
/// writes it to `%TEMP%`, and spawns it silently.
pub fn download_and_launch_installer(info: &ReleaseInfo) -> Result<(), String> {
    if !is_trusted_github_https_url(&info.download_url) {
        return Err("رابط التحميل غير موثوق".to_string());
    }

    let client = WinHttpClient::new();
    let installer_bytes = client.download_file_bytes(&info.download_url)?;
    if installer_bytes.len() < 1024 || &installer_bytes[..2] != b"MZ" {
        return Err("ملف التحديث الذي تم تحميله غير صالح".to_string());
    }

    if let Some(sums_url) = &info.sha256sums_url {
        if !is_trusted_github_https_url(sums_url) {
            return Err("رابط ملف التحقق SHA256 غير موثوق".to_string());
        }
        let sums_bytes = client.download_file_bytes(sums_url)?;
        let sums_text = String::from_utf8_lossy(&sums_bytes);
        let expected = find_expected_sha256(&sums_text, &info.asset_name)
            .ok_or_else(|| "لم يتم العثور على بصمة التحقق لملف التثبيت".to_string())?;
        let actual = sha256_hex(&installer_bytes);
        if actual != expected {
            return Err("فشل التحقق الأمني (SHA-256) لملف التحديث — تم إلغاء التثبيت".to_string());
        }
    }

    let safe_ver: String = info
        .version
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '.')
        .collect();
    let dest = std::env::temp_dir().join(format!("Lamhah-Update-{safe_ver}.exe"));
    std::fs::write(&dest, &installer_bytes)
        .map_err(|e| format!("تعذر حفظ ملف التحديث المؤقت: {e}"))?;

    Command::new(&dest)
        .args(["/SILENT", "/SP-", "/SUPPRESSMSGBOXES", "/NORESTART"])
        .spawn()
        .map_err(|e| format!("تعذر تشغيل مثبّت التحديث: {e}"))?;

    Ok(())
}

pub fn find_expected_sha256(sums_text: &str, filename: &str) -> Option<String> {
    let target = filename.trim().to_ascii_lowercase();
    for line in sums_text.lines() {
        let trimmed = line.trim().trim_start_matches('\u{FEFF}');
        if trimmed.is_empty() {
            continue;
        }
        let mut parts = trimmed.split_whitespace();
        let hash = parts.next()?;
        let name = parts.next()?.trim_start_matches('*');
        if name.to_ascii_lowercase() == target
            && hash.len() == 64
            && hash.bytes().all(|b| b.is_ascii_hexdigit())
        {
            return Some(hash.to_ascii_lowercase());
        }
    }
    None
}

/// Pure-Rust FIPS 180-4 SHA-256 (zero external crate dependencies).
pub fn sha256_hex(data: &[u8]) -> String {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];

    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];

    let bit_len = (data.len() as u64) * 8;
    let mut padded = Vec::with_capacity(((data.len() + 9 + 63) / 64) * 64);
    padded.extend_from_slice(data);
    padded.push(0x80);
    while (padded.len() % 64) != 56 {
        padded.push(0);
    }
    padded.extend_from_slice(&bit_len.to_be_bytes());

    let mut w = [0u32; 64];
    for chunk in padded.chunks_exact(64) {
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                chunk[i * 4],
                chunk[i * 4 + 1],
                chunk[i * 4 + 2],
                chunk[i * 4 + 3],
            ]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }

        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);

            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }

        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
        h[5] = h[5].wrapping_add(f);
        h[6] = h[6].wrapping_add(g);
        h[7] = h[7].wrapping_add(hh);
    }

    let mut out = String::with_capacity(64);
    for word in h {
        use std::fmt::Write;
        let _ = write!(&mut out, "{word:08x}");
    }
    out
}
