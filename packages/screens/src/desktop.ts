// Copyright 2025 The Oikome Authors
// SPDX-License-Identifier: Apache-2.0

export type DesktopInfo = {
  version: string;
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

export function isDesktop() {
  return core() !== undefined;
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
