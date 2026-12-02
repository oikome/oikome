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

//! The connection check: read the first chart card on the home's Home the
//! way the phone's Home page will, and say which way the call went.

use serde::Serialize;

use crate::{MobileSession, PeerConnection, Route, SessionError};

/// One connection to the home, as the check reports it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PathStep {
    pub transport: String,
    pub address: String,
    pub dialed: bool,
}

impl From<PeerConnection> for PathStep {
    fn from(connection: PeerConnection) -> Self {
        Self {
            transport: connection.transport.to_string(),
            address: connection.address,
            dialed: connection.dialed,
        }
    }
}

/// A chart card read from the home.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HomeCardRead {
    pub home: String,
    pub card: String,
    pub chart: String,
    pub space: String,
    pub table: String,
    pub groups: usize,
    pub series: usize,
    pub matched: u64,
    /// The peer-to-peer connections the calls went over; empty when they
    /// went to the home's Flight endpoint.
    pub path: Vec<PathStep>,
}

fn unexpected(what: &str) -> SessionError {
    SessionError::Unreachable(format!("unexpected answer: {what}"))
}

/// Read the home's Home cards, then the first chart card's chart, by `route`.
pub async fn read_home_card(
    session: &MobileSession,
    route: Route,
) -> Result<HomeCardRead, SessionError> {
    let info = session
        .call(route, "node_info", serde_json::json!({}))
        .await?;
    let info: serde_json::Value =
        serde_json::from_slice(&info.body).map_err(|_| unexpected("node_info"))?;
    let card = info["homeCards"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|card| card["chart"].is_object())
        .ok_or_else(|| SessionError::Unreachable("Home has no chart card".to_string()))?;
    let chart = &card["chart"];
    let (Some(space), Some(table), Some(config)) = (
        chart["space"].as_str(),
        chart["table"].as_str(),
        chart["config"].as_str(),
    ) else {
        return Err(unexpected("a chart card"));
    };
    let spec: serde_json::Value =
        serde_json::from_str(config).map_err(|_| unexpected("a chart's description"))?;
    let result = session
        .call(
            route,
            "analysis_chart",
            serde_json::json!({ "space": space, "table": table, "spec": spec }),
        )
        .await?;
    let result: serde_json::Value =
        serde_json::from_slice(&result.body).map_err(|_| unexpected("analysis_chart"))?;
    let count = |key: &str| result[key].as_array().map_or(0, Vec::len);
    Ok(HomeCardRead {
        home: info["name"].as_str().unwrap_or_default().to_string(),
        card: card["id"].as_str().unwrap_or_default().to_string(),
        chart: chart["name"].as_str().unwrap_or_default().to_string(),
        space: space.to_string(),
        table: table.to_string(),
        groups: count("groups"),
        series: count("series"),
        matched: result["matched"].as_u64().unwrap_or(0),
        path: session
            .path()
            .await
            .into_iter()
            .map(PathStep::from)
            .collect(),
    })
}
