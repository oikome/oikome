// Copyright 2025 The Oikome Authors
// SPDX-License-Identifier: Apache-2.0

import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { App, savedTheme, startLanguage } from "@oikome/screens";
import "@oikome/ui/tokens.css";
import "@oikome/ui/ui.css";
import "@oikome/screens/screens.css";
import { mobileClient } from "./client";
import { createPhone } from "./phone";

document.documentElement.dataset.theme = savedTheme();
document.documentElement.dataset.client = "phone";

const root = document.getElementById("root");
if (root) {
  void startLanguage().then(() =>
    createRoot(root).render(
      <StrictMode>
        <App client={mobileClient} phone={createPhone()} />
      </StrictMode>,
    ),
  );
}
