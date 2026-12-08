# BTA-Rust parity requirements

The project target is **100% parity with Better than Adventure! Java Edition 8.0.1**. Use the pinned `bta-client-v8.0.1-client.jar` as the authoritative reference for behavior and presentation. This applies to gameplay, world generation, saves, controls, audio, rendering, and UI.

- Check the Java implementation and observable results before changing behavior or presentation. Resolve conflicting documentation against the pinned build.
- Match the Java behavior and presentation wherever the task calls for parity. Ask before introducing an approximation, a new interpretation, a convenience feature, or a redesigned UI.
- Run the relevant comparisons described in [docs/parity.md](docs/parity.md). Use disposable copies for save tests. Report the cases verified and any differences or limits in coverage.
- Treat gaps and blocked work as open. Claim 100% parity only when the evidence supports it across the stated scope.
