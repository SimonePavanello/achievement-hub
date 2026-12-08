## Summary

<!-- What does this change and why? Link the issue it closes, e.g. "Closes #123". -->

## Type of change

- [ ] Bug fix
- [ ] Feature
- [ ] Provider integration
- [ ] Documentation
- [ ] Refactoring / maintenance

## Checklist

- [ ] `cargo fmt --all`, `cargo clippy --workspace --all-targets -- -D warnings` and `cargo test --workspace` pass
- [ ] `npm run lint`, `npm run typecheck`, `npm test` and `npm run build` pass in `web/` (if touched)
- [ ] Tests cover the change (no real provider API calls in tests)
- [ ] Documentation updated (`docs/`, README, `.env.example`, CHANGELOG `Unreleased`)
- [ ] No secrets, tokens or personal data in code, fixtures or logs
- [ ] Missing provider data is shown as unavailable / unsupported / not synced, never invented
- [ ] Metrics from different providers are not added together

### For provider integrations

- [ ] Passes the legitimacy policy (`docs/PROVIDER_INTEGRATION.md` §2)
- [ ] `docs/PROVIDER_INTEGRATION.md` updated with endpoints, capabilities and limitations
- [ ] Declares only capabilities that are actually implemented
