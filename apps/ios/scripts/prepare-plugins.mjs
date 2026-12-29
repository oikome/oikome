// Copyright 2025 The Oikome Authors
// SPDX-License-Identifier: Apache-2.0

// The Home cards of Oikome's own plugins that run on iPhone, packaged in the
// app: the packages crates/oikome-api/built-in-plugins.json names, as the
// data center is built with them. A package is taken from
// OIKOME_BUILT_IN_PLUGINS, then from the target directory where the data
// center's build keeps them, else downloaded from the plugin repository's
// release; each is checked against its SHA-256.

import { createHash } from "node:crypto";
import { cpSync, existsSync, mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { inflateRawSync } from "node:zlib";

const root = resolve(import.meta.dirname, "../../..");
const pins = JSON.parse(readFileSync(resolve(root, "crates/oikome-api/built-in-plugins.json"), "utf8"));
const cache = resolve(root, process.env.CARGO_TARGET_DIR ?? "target", "built-in-plugins");

const sha256 = (bytes) => createHash("sha256").update(bytes).digest("hex");

async function packageOf({ id, version, sha256: expected }) {
  const name = `${id}-${version}.zip`;
  const given = process.env.OIKOME_BUILT_IN_PLUGINS && resolve(process.env.OIKOME_BUILT_IN_PLUGINS, name);
  if (given && existsSync(given)) {
    const bytes = readFileSync(given);
    if (sha256(bytes) !== expected) console.warn(`built-in plugin ${name} is taken from ${given} and differs from built-in-plugins.json`);
    return bytes;
  }
  const cached = resolve(cache, name);
  if (existsSync(cached)) {
    const bytes = readFileSync(cached);
    if (sha256(bytes) === expected) return bytes;
  }
  const url = `${pins.release}/${name}`;
  const response = await fetch(url);
  if (!response.ok) throw new Error(`could not download the built-in plugin ${name} from ${url}: HTTP ${response.status}`);
  const bytes = Buffer.from(await response.arrayBuffer());
  if (sha256(bytes) !== expected) throw new Error(`the built-in plugin ${name} from ${url} is not the one built-in-plugins.json names`);
  mkdirSync(cache, { recursive: true });
  writeFileSync(cached, bytes);
  return bytes;
}

/** The files of a ZIP (stored or deflated), by their names; an unsafe name is refused. */
function unzip(bytes) {
  let end = bytes.length - 22;
  while (end >= 0 && bytes.readUInt32LE(end) !== 0x06054b50) end -= 1;
  if (end < 0) throw new Error("not a ZIP");
  const count = bytes.readUInt16LE(end + 10);
  let at = bytes.readUInt32LE(end + 16);
  const files = new Map();
  for (let i = 0; i < count; i += 1) {
    if (bytes.readUInt32LE(at) !== 0x02014b50) throw new Error("a broken ZIP");
    const method = bytes.readUInt16LE(at + 10);
    const size = bytes.readUInt32LE(at + 20);
    const nameLength = bytes.readUInt16LE(at + 28);
    const extra = bytes.readUInt16LE(at + 30);
    const comment = bytes.readUInt16LE(at + 32);
    const local = bytes.readUInt32LE(at + 42);
    const name = bytes.subarray(at + 46, at + 46 + nameLength).toString("utf8");
    at += 46 + nameLength + extra + comment;
    if (name.endsWith("/")) continue;
    if (name.startsWith("/") || name.includes("\\") || name.split("/").some((part) => part === ".." || part === "")) {
      throw new Error(`an unsafe file name in a plugin: ${name}`);
    }
    const start = local + 30 + bytes.readUInt16LE(local + 26) + bytes.readUInt16LE(local + 28);
    const data = bytes.subarray(start, start + size);
    if (method === 0) files.set(name, data);
    else if (method === 8) files.set(name, inflateRawSync(data));
    else throw new Error(`a plugin file compressed in a way Oikome doesn't read: ${name}`);
  }
  return files;
}

// The build that follows adds its own files: what earlier builds left would go into the app too.
const web = resolve(import.meta.dirname, "../Resources/web");
rmSync(web, { recursive: true, force: true });
const destination = resolve(web, "plugins");
mkdirSync(destination, { recursive: true });
for (const pin of pins.plugins) {
  const files = unzip(await packageOf(pin));
  const manifest = JSON.parse(files.get("oikome-plugin.json").toString("utf8"));
  if (!manifest.platforms?.ios || !manifest.capabilities?.cards?.length) continue;
  for (const [name, bytes] of files) {
    const path = resolve(destination, pin.id, name);
    mkdirSync(dirname(path), { recursive: true });
    writeFileSync(path, bytes);
  }
}
cpSync(resolve(root, "packages/plugin-sdk/sdk.js"), resolve(destination, "sdk.js"));
