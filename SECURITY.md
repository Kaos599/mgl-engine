# Security and data handling

This is a pre-release project. Report sensitive bugs privately using GitHub private vulnerability reporting if enabled, or contact the repository maintainer directly. Send a minimal reproduction with synthetic files and redacted URLs, version, operating system, observed behavior and expected result. Avoid public issue attachments containing transfer databases, headers, torrents with private trackers or crash dumps.

Use a dedicated account-private local state directory. SQLite holds full requests in plaintext, including signed URLs, credentials, cookies and proxy endpoints. Unix directories must be owned by the effective user and mode 0700. On Windows the host must provide a private ACL. Never share this state with other users. A database checksum detects accidental corruption. It cannot authenticate changes made by a local writer. Use OS-level encryption and limit backups according to the sensitivity of the sources.

Use trusted local output roots without untrusted concurrent writers. Keep the state directory separate from every output. Each torrent needs a dedicated private directory. Torrent metadata may contain tracker credentials. A local attacker able to replace directories or files during a transfer is outside the isolation provided by file locks. Avoid network filesystems. A lock coordinates cooperating processes on one host.

A downloader can contact remote peers and arbitrary addresses provided by a caller. Treat links, torrent trackers and proxy settings as network capabilities. A service accepting untrusted input needs a separate egress policy and sandbox. The CLI is a local client. Do not expose it as a network service without that isolation. Set private discovery before adding private magnets. Enforce VPN or no-network requirements at the OS level as well as in the host. A queue hold takes effect asynchronously.

Search sends titles to eligible providers. Configure only trusted endpoints and proxies. User-supplied mirrors and Torznab URLs may reach private networks. Keep API keys in the environment or a host secret store. Search results are untrusted and can include private hashes. Selected private metainfo is stored in the queue record and may contain passkeys. Use a consistent worker version across clients. Older workers cannot read embedded private files. See [search privacy](docs/search.md).

The terminal interface uses the same CLI. Search terms, signed URLs and magnets can appear in process arguments and terminal history. Run on a trusted host with a trusted Python installation and keep local torrent files unchanged until loaded. See [the terminal guide](docs/terminal.md).

Supply an independently trusted SHA-256 for HTTP authenticity checks. Without one the engine records a digest after download for later drift detection. A torrent's piece hashes validate bytes against its metadata. Authenticate that metadata separately. Never execute downloaded content automatically.
