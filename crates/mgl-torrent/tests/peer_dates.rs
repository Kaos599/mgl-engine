//! A saved v1.8 peer can be read and written with its subsecond UTC instant intact.
use mgl_torrent::librqbit::dht::DhtConfig;
use serde_json::json;

#[test]
fn dht_peer_store_reads_prior_utc_timestamps() {
    let key = "1".repeat(40);
    for time in ["2025-01-02T03:04:05Z", "2025-01-02T03:04:05.123456789Z"] {
        let old = json!({"self_id": key, "max_remembered_peers":1000,"max_remembered_tokens":1000,"max_distance":key,
            "tokens":[],"peers":{(key.clone()):[{"addr":"127.0.0.1:1234","time":time}]}});
        let config = DhtConfig {
            peer_store: Some(serde_json::from_value(old).unwrap()),
            ..Default::default()
        };
        let stored = serde_json::to_value(config.peer_store.unwrap()).unwrap();
        assert_eq!(stored["peers"][&key][0]["time"], time);
    }
}
