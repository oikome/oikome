// Copyright 2025 The Oikome Authors
// SPDX-License-Identifier: Apache-2.0
//
// The connection check page: pair from a QR's text, then read a Home card
// over libp2p. The QR's text is cleared once used and never shown again.

const status = document.getElementById("status");
document.getElementById("pair").addEventListener("click", async () => {
  status.textContent = "Pairing…";
  try {
    const home = await window.__TAURI__.core.invoke("pair", { qr: document.getElementById("qr").value });
    document.getElementById("qr").value = "";
    status.textContent = `Paired with ${home}.`;
  } catch (error) {
    status.textContent = `Pairing failed: ${error}`;
  }
});
document.getElementById("read").addEventListener("click", async () => {
  status.textContent = "Reading over libp2p…";
  try {
    const read = await window.__TAURI__.core.invoke("read_home");
    const path = read.path.map((step) => `${step.transport} ${step.address}`).join(", ");
    status.textContent = `Read “${read.chart}” from ${read.home}: ${read.groups} groups over ${path}.`;
  } catch (error) {
    status.textContent = `Remote read failed: ${error}`;
  }
});
