use std::fs;
use std::path::{Path, PathBuf};

use cleanmgr_core::interop::local_app_data_dir;

struct EmbeddedAsset {
    rel_path: &'static str,
    bytes: &'static [u8],
}

const EMBEDDED_ASSETS: &[EmbeddedAsset] = &[
    EmbeddedAsset {
        rel_path: "bin/windata.ini",
        bytes: include_bytes!("../../../data/bin/windata.ini"),
    },
    EmbeddedAsset {
        rel_path: "bin/packages/locale.ini",
        bytes: include_bytes!("../../../data/bin/packages/locale.ini"),
    },
    EmbeddedAsset {
        rel_path: "bin/packages/ui.ini",
        bytes: include_bytes!("../../../data/bin/packages/ui.ini"),
    },
    EmbeddedAsset {
        rel_path: "scripts/#Rules.txt",
        bytes: include_bytes!("../../../data/scripts/#Rules.txt"),
    },
    EmbeddedAsset {
        rel_path: "scripts/Adobe Media Cache.csc",
        bytes: include_bytes!("../../../data/scripts/Adobe Media Cache.csc"),
    },
    EmbeddedAsset {
        rel_path: "scripts/Brave Browser Cache.csc",
        bytes: include_bytes!("../../../data/scripts/Brave Browser Cache.csc"),
    },
    EmbeddedAsset {
        rel_path: "scripts/Discord Cache.csc",
        bytes: include_bytes!("../../../data/scripts/Discord Cache.csc"),
    },
    EmbeddedAsset {
        rel_path: "scripts/Epic & Battle.net Caches.csc",
        bytes: include_bytes!("../../../data/scripts/Epic & Battle.net Caches.csc"),
    },
    EmbeddedAsset {
        rel_path: "scripts/Google Chrome Cache.csc",
        bytes: include_bytes!("../../../data/scripts/Google Chrome Cache.csc"),
    },
    EmbeddedAsset {
        rel_path: "scripts/Google Chrome History.csc",
        bytes: include_bytes!("../../../data/scripts/Google Chrome History.csc"),
    },
    EmbeddedAsset {
        rel_path: "scripts/Microsoft Edge Cache.csc",
        bytes: include_bytes!("../../../data/scripts/Microsoft Edge Cache.csc"),
    },
    EmbeddedAsset {
        rel_path: "scripts/Microsoft Teams & Slack Cache.csc",
        bytes: include_bytes!("../../../data/scripts/Microsoft Teams & Slack Cache.csc"),
    },
    EmbeddedAsset {
        rel_path: "scripts/Mozilla Firefox Cache.csc",
        bytes: include_bytes!("../../../data/scripts/Mozilla Firefox Cache.csc"),
    },
    EmbeddedAsset {
        rel_path: "scripts/Opera Cache.csc",
        bytes: include_bytes!("../../../data/scripts/Opera Cache.csc"),
    },
    EmbeddedAsset {
        rel_path: "scripts/Spotify & Steam Caches.csc",
        bytes: include_bytes!("../../../data/scripts/Spotify & Steam Caches.csc"),
    },
    EmbeddedAsset {
        rel_path: "scripts/Telegram, WhatsApp & Zoom Cache.csc",
        bytes: include_bytes!("../../../data/scripts/Telegram, WhatsApp & Zoom Cache.csc"),
    },
    EmbeddedAsset {
        rel_path: "scripts/Visual Studio Code Cache.csc",
        bytes: include_bytes!("../../../data/scripts/Visual Studio Code Cache.csc"),
    },
    EmbeddedAsset {
        rel_path: "scripts/Vivaldi Cache.csc",
        bytes: include_bytes!("../../../data/scripts/Vivaldi Cache.csc"),
    },
    EmbeddedAsset {
        rel_path: "scripts/Waterfox Cache.csc",
        bytes: include_bytes!("../../../data/scripts/Waterfox Cache.csc"),
    },
    EmbeddedAsset {
        rel_path: "scripts/Windows Defender.csc",
        bytes: include_bytes!("../../../data/scripts/Windows Defender.csc"),
    },
    EmbeddedAsset {
        rel_path: "scripts/Windows Downloads.csc",
        bytes: include_bytes!("../../../data/scripts/Windows Downloads.csc"),
    },
    EmbeddedAsset {
        rel_path: "scripts/Windows Error Reporting.csc",
        bytes: include_bytes!("../../../data/scripts/Windows Error Reporting.csc"),
    },
    EmbeddedAsset {
        rel_path: "scripts/Windows Event Viewer Logs.csc",
        bytes: include_bytes!("../../../data/scripts/Windows Event Viewer Logs.csc"),
    },
    EmbeddedAsset {
        rel_path: "scripts/Windows Font Cache.csc",
        bytes: include_bytes!("../../../data/scripts/Windows Font Cache.csc"),
    },
    EmbeddedAsset {
        rel_path: "scripts/Windows Icon Cache.csc",
        bytes: include_bytes!("../../../data/scripts/Windows Icon Cache.csc"),
    },
    EmbeddedAsset {
        rel_path: "scripts/Windows Installer Cache.csc",
        bytes: include_bytes!("../../../data/scripts/Windows Installer Cache.csc"),
    },
    EmbeddedAsset {
        rel_path: "scripts/Windows Logs.csc",
        bytes: include_bytes!("../../../data/scripts/Windows Logs.csc"),
    },
    EmbeddedAsset {
        rel_path: "scripts/Windows MUICache.csc",
        bytes: include_bytes!("../../../data/scripts/Windows MUICache.csc"),
    },
    EmbeddedAsset {
        rel_path: "scripts/Windows Remote Desktop Cache.csc",
        bytes: include_bytes!("../../../data/scripts/Windows Remote Desktop Cache.csc"),
    },
    EmbeddedAsset {
        rel_path: "scripts/Windows Shadow Copies.csc",
        bytes: include_bytes!("../../../data/scripts/Windows Shadow Copies.csc"),
    },
    EmbeddedAsset {
        rel_path: "scripts/Windows Update Logs.csc",
        bytes: include_bytes!("../../../data/scripts/Windows Update Logs.csc"),
    },
];

pub fn ensure_standalone_data_dir(fallback_base: &Path) -> PathBuf {
    let local_app_data = local_app_data_dir();
    let target_dir = if !local_app_data.is_empty() {
        PathBuf::from(local_app_data)
            .join("CleanmgrPlusModern-rs")
            .join("data")
    } else {
        fallback_base.join("data")
    };

    for asset in EMBEDDED_ASSETS {
        let dest = target_dir.join(asset.rel_path);
        if !dest.exists() {
            if let Some(parent) = dest.parent() {
                let _ = fs::create_dir_all(parent);
            }
            let _ = fs::write(&dest, asset.bytes);
        }
    }

    target_dir
}
