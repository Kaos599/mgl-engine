// Use the exact predicate compiled into the vendored protocol.
#[path = "../../../vendor/librqbit/src/torrent_state/live/pex_scope.rs"]
mod pex_scope;

#[test]
fn restrict_local_addresses_before_encoding_peer_exchange() {
    use pex_scope::visible;
    let remote = "203.0.113.7:1091".parse().unwrap();
    let lan = "192.168.0.20:80".parse().unwrap();
    let localhost = "127.0.0.1:80".parse().unwrap();
    for hidden in [
        "127.0.0.1:81",
        "192.168.99.1:123",
        "169.254.2.1:123",
        "100.64.1.1:123",
        "[::ffff:100.127.1.1]:123",
        "[::1]:81",
        "[fe80::3]:123",
        "[fc00::1]:123",
        "[::ffff:10.0.0.5]:123",
        "[::]:1",
        "224.0.0.1:123",
        "203.0.113.1:0",
    ] {
        assert!(!visible(remote, hidden.parse().unwrap()), "{hidden}");
    }
    assert!(!visible(lan, localhost));
    assert!(visible(localhost, localhost));
    assert!(visible(lan, "10.1.1.1:1024".parse().unwrap()));
    assert!(visible(remote, "[2001:db8::1]:8080".parse().unwrap()));
}
