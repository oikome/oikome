// Copyright 2025 The Oikome Authors
// SPDX-License-Identifier: Apache-2.0

export type DesktopInfo = {
  version: string;
  /** `macos` or `windows`. */
  platform: string;
  background: boolean;
  launchAtLogin: boolean;
  cliInstalled: boolean;
};

type TauriCore = {
  invoke: <T>(command: string, args?: Record<string, unknown>) => Promise<T>;
};

declare global {
  interface Window {
    __TAURI__?: { core: TauriCore };
  }
}

function core() {
  return window.__TAURI__?.core;
}

/** Whether the device showing the page is an Apple one, whose keyboards
 * have ⌘ where others have Ctrl. */
export function onApple() {
  return /Mac|iPhone|iPad|iPod/.test(navigator.platform || navigator.userAgent);
}

/** The desktop app's window; the iPhone app has the Tauri bridge too. */
export function isDesktop() {
  return core() !== undefined && document.documentElement.dataset.client !== "phone";
}

export function desktopInfo() {
  return core()!.invoke<DesktopInfo>("info");
}

export async function setDesktopBackground(enabled: boolean) {
  await core()!.invoke("set_background", { enabled });
}

export async function setDesktopLaunchAtLogin(enabled: boolean) {
  await core()!.invoke("set_launch_at_login", { enabled });
}

export async function installDesktopCommandLine() {
  await core()!.invoke("install_command_line");
}
