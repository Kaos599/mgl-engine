# Extraction roadmap

Baseline verified against the final [v1.8 release](https://github.com/Kaos599/Maglev/releases/tag/v1.8), commit de80a1dcf3865e2352f253a4783e006f95d6b5ea.

1. Preserve the source licence, inventory dependencies and isolate optional processing.
2. Port HTTP, the modified torrent stack and behavioral tests independently.
3. Connect both protocols to a durable queue, worker and command line client.
4. Exercise fault recovery, external consumers, platform builds and formal checks.
5. Measure matched workloads, review findings and document remaining integration gates before promotion.
