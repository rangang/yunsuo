#!/usr/bin/env node
/**
 * 统一同步全仓库版本号，防止桌面端、CLI、官网与更新器之间发生版本漂移。
 * 用法：node scripts/sync-version.mjs 0.4.1
 */
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const nextVersion = (process.argv[2] ?? "").trim().replace(/^v/, "");
if (!/^\d+\.\d+\.\d+(?:-[0-9A-Za-z.-]+)?$/.test(nextVersion)) {
  console.error("用法: node scripts/sync-version.mjs <semver>，例如 0.4.1");
  process.exit(1);
}

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");

function updateFile(relPath, replacer) {
  const abs = path.join(root, relPath);
  const raw = fs.readFileSync(abs, "utf8");
  const updated = replacer(raw);
  if (updated === raw) {
    console.log(`  [skip] ${relPath} (already ${nextVersion})`);
    return;
  }
  fs.writeFileSync(abs, updated, "utf8");
  console.log(`  [ok]   ${relPath} -> ${nextVersion}`);
}

console.log(`同步全仓库版本号至 ${nextVersion}:`);

updateFile("package.json", (s) =>
  s.replace(/("version"\s*:\s*")[^"]+(")/, `$1${nextVersion}$2`)
);
updateFile("src-tauri/tauri.conf.json", (s) =>
  s.replace(/("version"\s*:\s*")[^"]+(")/, `$1${nextVersion}$2`)
);
updateFile("src-tauri/Cargo.toml", (s) =>
  s.replace(/^(version\s*=\s*")[^"]+(")/m, `$1${nextVersion}$2`)
);
updateFile("yunsuo-cli/Cargo.toml", (s) =>
  s.replace(/^(version\s*=\s*")[^"]+(")/m, `$1${nextVersion}$2`)
);
updateFile("website/package.json", (s) =>
  s.replace(/("version"\s*:\s*")[^"]+(")/, `$1${nextVersion}$2`)
);
updateFile("website/docs/.vitepress/theme/utils/releases.ts", (s) =>
  s.replace(/(export const DEFAULT_VERSION = ')[^']+(')/, `$1${nextVersion}$2`)
);
updateFile("src/stores/updater.ts", (s) =>
  s.replace(/(const currentVersion = ref\(")[^"]+("\))/, `$1${nextVersion}$2`)
);
