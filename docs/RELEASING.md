# Releasing

Pushing a version tag builds everything; a person looks at it and publishes.

## Once: the update key

The desktop app installs an update only if it is signed with the project's key. Without a key the installers still build, and the app says that it does not update itself.

1. Make the key pair on your own computer and choose a password:

   ```sh
   pnpm --filter @speedycharts/desktop tauri signer generate -w speedycharts-update.key
   ```

2. In the GitHub repository, under Settings → Secrets and variables → Actions, add
   - the secret `TAURI_SIGNING_PRIVATE_KEY`: the content of `speedycharts-update.key`;
   - the secret `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`: its password;
   - the variable `SPEEDYCHARTS_UPDATE_KEY`: the content of `speedycharts-update.key.pub`.
3. Keep the key file and password somewhere safe, outside the repository. If they are lost, installed copies can't update to later releases.

## Each release

1. Set the same version in `Cargo.toml` (`workspace.package`), `apps/desktop/src-tauri/tauri.conf.json`, and `package.json` in `packages/chart`, `packages/react`, `packages/widgets` and `apps/desktop`. Commit.
2. Wait for CI to pass on that commit.
3. Tag it (`v0.1.0`) and push the tag. The Release workflow checks that the tag matches the app's version, then builds:
   - Windows `.msi`, macOS `.dmg` (Apple silicon and Intel), Linux `.AppImage`;
   - the MCP server for each system, `speedycharts-mcp-*.zip` or `.tar.gz`;
   - the three npm packages;
   - `latest.json`, which installed copies read, if there is a key;
   - `SHA256SUMS.txt`.
4. Open the draft release, install and try it on at least one computer, edit the notes, and publish. Installed copies offer an update once the release is published, when their user asks for one.
5. Publish the npm packages from the release's files, `chart` before the others:

   ```sh
   npm publish speedycharts-chart-0.1.0.tgz --access public
   ```

The workflow can also be started by hand from the Actions page. It then builds the same files without making a release.

## Not signed for the operating system

The installers carry no Windows or Apple certificate, so Windows SmartScreen and macOS Gatekeeper warn on first start. That needs paid certificates; Tauri reads them from further secrets when there are any.
