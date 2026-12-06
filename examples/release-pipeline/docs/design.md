# Release pipeline design

1. A contributor opens a pull request. CI runs the checks on the pull request.
2. The ruleset on `main` allows merging only when the pull request checks pass.
3. The push to `main` runs the checks again and, when they pass, the deploy job assumes the
   `deploy` role through GitHub OIDC and applies the commit at main's tip.
4. The `deploy` role trusts only `refs/heads/main`. Pull request jobs do not request `id-token: write`.
5. **Hotfix path.** A maintainer can run the `deploy` workflow manually (`workflow_dispatch`) on main
   to ship an urgent fix. The manual run skips the checks to save time.
6. A scheduled drift check compares production with the last applied state and opens an Issue.
   The Issue closes when a recheck matches.
