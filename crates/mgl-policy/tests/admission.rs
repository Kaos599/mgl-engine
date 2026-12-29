//! Maglev v1.8's shared TypeScript and Kotlin vectors. Interpret Android
//! paths here only. The public API consumes volume observations on any OS.
use mgl_policy::*;
use serde_json::Value;

fn volume(path: &Value) -> Option<String> {
    let mut parts = path.as_str()?.strip_prefix('/')?.split('/');
    match parts.next()? {
        "sdcard" | "data" => Some("internal".into()),
        "storage" => Some(match parts.next()? {
            "emulated" | "self" => "internal".into(),
            name => name.to_lowercase(),
        }),
        "mnt" if parts.next()? == "media_rw" => Some(parts.next()?.to_lowercase()),
        _ => None,
    }
}

fn demand(row: &Value, torrent: bool) -> Demand {
    let (size, downloaded) = if torrent {
        ("includedBytes", "downloadedBytes")
    } else {
        ("size", "downloaded")
    };
    let size = row[size].as_u64();
    let downloaded = row[downloaded].as_u64().unwrap_or_default();
    let state = if row["finished"] == true || row["state"] == "finished" {
        let delivery = if row["copyFailedReason"] == "too_big" {
            Delivery::None
        } else if row["copyFailed"] == true {
            Delivery::Retry
        } else if row["copyPending"] == true {
            let progress = row
                .get("copyAdmissionProgress")
                .unwrap_or(&row["copyProgress"])
                .as_f64()
                .unwrap_or_default();
            let credited = if !torrent
                && (0.0..=1.0).contains(&progress)
                && (row.get("copyTargetPath").is_none() || volume(&row["copyTargetPath"]).is_some())
            {
                (size.unwrap() as f64 * progress) as u64
            } else {
                0
            };
            Delivery::Pending { credited }
        } else {
            Delivery::None
        };
        WriteState::Finished(delivery)
    } else if row["pausedBy"] == "user" {
        WriteState::Stopped
    } else if torrent {
        WriteState::Writing
    } else {
        match row["state"].as_str().unwrap() {
            "queued" | "downloading" | "resolving" | "paused" => WriteState::Writing,
            "verifying" => WriteState::Verifying,
            "error"
                if row["errorCode"] == "NETWORK"
                    || row["errorCode"] == "STALLED"
                    || (row["errorCode"] == "HTTP_STATUS"
                        && retryable_status(row["httpStatus"].as_u64().unwrap() as u16)) =>
            {
                WriteState::Retrying
            }
            _ => WriteState::Stopped,
        }
    };
    Demand {
        size,
        downloaded,
        state,
    }
}

fn owed(input: &Value, drive: Option<String>, root: Option<&str>) -> u64 {
    let mut sum = 0;
    for (kind, torrent, folder) in [
        ("downloads", false, "folder"),
        ("torrents", true, "outputFolder"),
    ] {
        for row in input[kind].as_array().unwrap() {
            let demand = demand(row, torrent);
            if drive.is_none() || volume(&row[folder]).is_none() || volume(&row[folder]) == drive {
                sum += demand.pending();
            }
            let copying = if let Some(target) = row.get("copyTargetPath") {
                volume(target).is_none() || volume(target) == drive
            } else {
                root.zip(row[folder].as_str())
                    .is_some_and(|(root, path)| std::path::Path::new(path).starts_with(root))
            };
            if copying {
                sum += demand.copy_owed();
            }
        }
    }
    sum
}

#[test]
fn shared_admission_vectors() {
    let vectors: Vec<Value> = serde_json::from_str(include_str!("admission-vectors.json")).unwrap();
    assert_eq!(vectors.len(), 59);
    for v in vectors {
        let label = &v["name"];
        let drives = v.get("drives");
        let info = drives.unwrap_or(&v["space"]);
        let own = volume(&info["path"]);
        let target = volume(&info["targetPath"]);
        let staged = info["mode"] == "staging";
        let target_free = info["targetFreeBytes"].as_u64();
        let two_copies = v["stagingFactor"].as_u64().map_or_else(
            || {
                staged
                    && (target_free.is_none() || target.is_none() || own.is_none() || own == target)
            },
            |n| n == 2,
        );
        if let Some(factor) = v.get("expectStagingFactor") {
            assert_eq!(factor, if two_copies { 2 } else { 1 }, "{label}");
        }
        let mut pending = v["pendingNeed"]
            .as_u64()
            .unwrap_or_else(|| owed(&v, own, None));
        if let Some(expected) = v.get("expectPendingNeed") {
            assert_eq!(expected, pending, "{label}");
        }
        let (mut free, reserve) = if drives.is_some() {
            (
                info["freeBytes"].as_u64().unwrap(),
                reserve_bytes(info["totalBytes"].as_u64().unwrap()),
            )
        } else {
            (v["freeBytes"].as_u64().unwrap(), 200 << 20)
        };
        if drives.is_some() {
            let card = if staged {
                owed(&v, target, info["stagingRoot"].as_str())
            } else {
                0
            };
            assert_eq!(v["expectCardOwed"], card, "{label}");
            if let Some(other) = target_free {
                if two_copies {
                    free = free.min(other);
                } else if i128::from(other) - i128::from(card)
                    < i128::from(free) - i128::from(pending)
                {
                    free = other;
                    pending = card;
                }
            }
        }
        let verdict = Volume {
            free,
            pending,
            reserve,
        }
        .admit(v["selectionBytes"].as_u64().unwrap(), two_copies);
        assert_eq!(v["expect"], format!("{verdict:?}"), "{label}");
    }
}

#[test]
fn huge_request_cannot_overflow_into_a_fit() {
    let volume = Volume {
        free: u64::MAX,
        pending: u64::MAX,
        reserve: u64::MAX,
    };
    assert_eq!(volume.admit(u64::MAX, true), Admission::DoesntFit);
}
