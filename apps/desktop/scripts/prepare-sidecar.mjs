// Copyright 2025 The Oikome Authors
//
// Licensed under the Apache License, Version 2.0 (the "License");
// you may not use this file except in compliance with the License.
// You may obtain a copy of the License at
//
//     http://www.apache.org/licenses/LICENSE-2.0
//
// Unless required by applicable law or agreed to in writing, software
// distributed under the License is distributed on an "AS IS" BASIS,
// WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
// See the License for the specific language governing permissions and
// limitations under the License.

import { execFileSync } from "node:child_process";
import { copyFileSync, existsSync, mkdirSync, readdirSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";

// Copies the release `oikome` into the app as its sidecar, with DuckDB's
// library beside it: a framework in the Mac app, `duckdb.dll` in the folder
// the Windows app is installed in.
const root = fileURLToPath(new URL("../../..", import.meta.url));
const target = process.env.CARGO_TARGET_DIR ?? join(root, "target");
const triple = execFileSync("rustc", ["--print", "host-tuple"], { encoding: "utf8" }).trim();
const windows = triple.includes("windows");
const exe = windows ? ".exe" : "";
const binaries = join(root, "apps", "desktop", "src-tauri", "binaries");
mkdirSync(binaries, { recursive: true });
const sidecar = join(binaries, `oikome-${triple}${exe}`);
copyFileSync(join(target, "release", `oikome${exe}`), sidecar);
if (!windows) {
  execFileSync("install_name_tool", ["-add_rpath", "@executable_path/../Frameworks", sidecar]);
}
const downloads = join(target, "duckdb-download", triple);
const versions = readdirSync(downloads, { withFileTypes: true })
  .filter((entry) => entry.isDirectory())
  .map((entry) => entry.name)
  .sort((a, b) => b.localeCompare(a, "en", { numeric: true }));
const name = windows ? "duckdb.dll" : "libduckdb.dylib";
const library = versions
  .map((version) => join(downloads, version, name))
  .find((path) => existsSync(path));
if (!library) throw new Error(`${name} was not downloaded by the Oikome build`);
const bundledLibrary = join(binaries, name);
if (windows) {
  copyFileSync(library, bundledLibrary);
} else {
  const architectures = execFileSync("lipo", ["-info", library], { encoding: "utf8" });
  if (architectures.includes("x86_64") && architectures.includes("arm64")) {
    execFileSync("lipo", ["-thin", "arm64", library, "-output", bundledLibrary]);
  } else {
    copyFileSync(library, bundledLibrary);
  }
}
console.log(`Prepared the Oikome sidecar and ${name}`);
