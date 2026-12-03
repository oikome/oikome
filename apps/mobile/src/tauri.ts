// Copyright 2025 The Oikome Authors
// SPDX-License-Identifier: Apache-2.0

/** The native bridge, always in this app's window (`withGlobalTauri`). */
export function tauri() {
  const core = window.__TAURI__?.core;
  if (!core) throw new Error("the iPhone app's native bridge is missing");
  return core;
}
