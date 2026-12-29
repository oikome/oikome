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

// The Rust core's one entry point (apps/ios/core/src/lib.rs).

#ifndef OIKOME_CORE_H
#define OIKOME_CORE_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

/// Called once per oikome_invoke, on a background thread: `body` is the
/// answer (a DeviceFailure as JSON when `ok` is false) and `meta` a JSON line
/// describing it; both are valid only during the call.
typedef void (*oikome_reply)(void *context, bool ok, const uint8_t *body, size_t len, const char *meta);

/// Run `command` ("start", "device_call", "phone_status", "inspect_pairing",
/// "pair", "disconnect", "forget_home", "file", "plugin_page") with its JSON
/// `input`, then call `reply(context, ...)`.
void oikome_invoke(const char *command, const uint8_t *input, size_t len, void *context, oikome_reply reply);

#endif
