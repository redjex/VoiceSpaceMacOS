// Avoid Finder AppleScript / mounted-image races in Tauri's decorative DMG builder.
import { mkdtempSync, mkdirSync, readFileSync, rmSync, symlinkSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { spawnSync } from "node:child_process";

if (process.platform !== "darwin") throw new Error("build:mac requires macOS");
const root = resolve(dirname(fileURLToPath(import.meta.url)), "..");
function run(command, args) {
  const result = spawnSync(command, args, { cwd: root, stdio: "inherit" });
  if (result.error) throw result.error;
  if (result.status !== 0) throw new Error(`${command} failed (${result.status})`);
}
run(join(root, "node_modules/.bin/tauri"), ["build", "--bundles", "app"]);
const bundle = join(root, "src-tauri/target/release/bundle");
const app = join(bundle, "macos/VoiceSpace.app");
// Tauri without a Developer ID may leave only the executable's linker signature.
// Seal the complete local app bundle; never replace a configured distribution identity.
if (!process.env.APPLE_SIGNING_IDENTITY) {
  run("codesign", ["--force", "--sign", "-", "--entitlements", join(root, "src-tauri/Entitlements.plist"), app]);
}
run("codesign", ["--verify", "--deep", "--strict", app]);
const version = JSON.parse(readFileSync(join(root, "src-tauri/tauri.conf.json"), "utf8")).version;
const arch = process.arch === "arm64" ? "aarch64" : "x64";
const output = join(bundle, "dmg", `VoiceSpace_${version}_${arch}.dmg`);
mkdirSync(dirname(output), { recursive: true });
const staging = mkdtempSync(join(tmpdir(), "voicespace-dmg-"));
try {
  run("ditto", [app, join(staging, "VoiceSpace.app")]);
  symlinkSync("/Applications", join(staging, "Applications"));
  run("hdiutil", ["create", "-ov", "-volname", "VoiceSpace", "-srcfolder", staging, "-format", "UDZO", output]);
  console.log(`Installer: ${output}`);
} finally {
  rmSync(staging, { recursive: true, force: true });
}
