# Working on MGL Engine

Start feature branches at dev. Commit implementation only on feature branches and target dev with each PR. Main requires explicit maintainer approval. Never publish crates or releases as part of development. Treat Kaos599/Maglev as read-only.

Preserve portable code and tests from the pinned Maglev v1.8 source. Document platform adaptations, patches and limitations. Keep the protocol feature sets independent. Include a regression test for each fix. Use deterministic local fixtures, avoid live swarms, and keep credentials, signed URLs, state and binary output out of Git.

Before submitting, run formatting, tests and applicable models. Update ROADMAP.md, MIGRATION.md and PARITY.md when evidence changes. Record the exact build and workload with measurements. Distinguish compiled, tested and unverified platforms.
