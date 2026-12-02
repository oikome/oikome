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

import { existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

// The updater settings of a release build, merged into the Tauri config:
// the endpoint, the public key that downloaded updates must be signed with,
// and, when the signing key is at hand, the signed update archive. Without a
// public key the app is built without updates.
const root = fileURLToPath(new URL("../../..", import.meta.url));
const generated = join(root, "tests", ".generated");
const publicKeyFile = join(generated, "updater.pub");
const pubkey = (process.env.TAURI_UPDATER_PUBKEY ??
  (existsSync(publicKeyFile) ? readFileSync(publicKeyFile, "utf8") : "")).trim();
const endpoint = process.env.OIKOME_UPDATE_ENDPOINT ??
  "https://github.com/oikome/oikome/releases/latest/download/latest.json";
const config = pubkey
  ? {
      bundle: { createUpdaterArtifacts: Boolean(process.env.TAURI_SIGNING_PRIVATE_KEY) },
      plugins: { updater: { endpoints: [endpoint], pubkey } },
    }
  : {};
const output = join(generated, "desktop-updater.conf.json");
mkdirSync(dirname(output), { recursive: true });
writeFileSync(output, `${JSON.stringify(config, null, 2)}\n`);
console.log(pubkey ? "Updates are on, checked at " + endpoint : "Updates are off: no updater public key");
