// Copyright 2025 The Oikome Authors
// SPDX-License-Identifier: Apache-2.0

import { scan, Format } from "@tauri-apps/plugin-barcode-scanner";
import type { PhonePlatform } from "@oikome/screens";
import { tauri } from "./tauri";

export function createPhone(): PhonePlatform {
  return {
    debug: import.meta.env.DEV,
    status: () => tauri().invoke("phone_status"),
    inspect: (qr) => tauri().invoke("inspect_pairing", { qr }),
    pair: async (qr) => {
      await tauri().invoke("pair", { qr });
    },
    scan: async () => {
      const result = await scan({ windowed: true, formats: [Format.QRCode] });
      return typeof result === "string" ? result : result.content;
    },
    disconnect: async () => {
      await tauri().invoke("disconnect");
    },
    forget: async () => {
      await tauri().invoke("forget_home");
    },
  };
}
