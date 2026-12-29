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

import Foundation

/// What the data center or this phone refused, as the Rust core words it (`DeviceFailure`).
struct Failure: Error, Decodable, Hashable {
    let code: String
    let message: String
    var reason: String?
    var params: [String: String]?
}

/// The Rust core's answer to one command: its bytes and the line describing them.
struct Reply {
    let body: Data
    let contentType: String
    let truncated: Bool
    let start: Int?
    let total: Int?
    /// For `file` and `plugin_page`: the page's status and headers.
    let status: Int
    let headers: [String: String]
}

private final class Waiting {
    let continuation: CheckedContinuation<Reply, Error>
    init(_ continuation: CheckedContinuation<Reply, Error>) { self.continuation = continuation }
}

/// The one way into the Rust core (`apps/ios/core`): a command, its JSON input, an answer later.
enum Core {
    static func invoke(_ command: String, _ input: some Encodable) async throws -> Reply {
        let body = try JSONEncoder().encode(input)
        return try await withCheckedThrowingContinuation { continuation in
            let context = Unmanaged.passRetained(Waiting(continuation)).toOpaque()
            body.withUnsafeBytes { bytes in
                oikome_invoke(command, bytes.bindMemory(to: UInt8.self).baseAddress, bytes.count, context) { context, ok, body, len, meta in
                    let waiting = Unmanaged<Waiting>.fromOpaque(context!).takeRetainedValue()
                    let data = body.map { Data(bytes: $0, count: len) } ?? Data()
                    let line = meta.flatMap { try? JSONSerialization.jsonObject(with: Data(String(cString: $0).utf8)) as? [String: Any] } ?? [:]
                    guard ok else {
                        let failure = (try? JSONDecoder().decode(Failure.self, from: data))
                            ?? Failure(code: "internal", message: String(decoding: data, as: UTF8.self))
                        waiting.continuation.resume(throwing: failure)
                        return
                    }
                    let headers = (line["headers"] as? [[String]] ?? []).reduce(into: [String: String]()) { all, pair in
                        if pair.count == 2 { all[pair[0]] = pair[1] }
                    }
                    waiting.continuation.resume(returning: Reply(
                        body: data,
                        contentType: line["contentType"] as? String ?? headers["Content-Type"] ?? "",
                        truncated: line["truncated"] as? Bool ?? false,
                        start: line["start"] as? Int,
                        total: line["total"] as? Int,
                        status: line["status"] as? Int ?? 200,
                        headers: headers))
                }
            }
        }
    }

    /// One read-only operation of the data center, decoded.
    static func call<T: Decodable>(_ operation: String, _ body: some Encodable = Empty(), as type: T.Type = T.self) async throws -> T {
        let reply = try await device(operation, body)
        return try JSONDecoder().decode(T.self, from: reply.body)
    }

    /// Told after each call home whether it was answered.
    @MainActor static var heard: (Bool) -> Void = { _ in }

    /// One operation's raw answer; table rows arrive as JSON (`Rows`).
    static func device(_ operation: String, _ body: some Encodable = Empty(), jsonRows: Bool = true) async throws -> Reply {
        do {
            let reply = try await invoke("device_call", DeviceCall(operation: operation, body: AnyEncodable(body), jsonRows: jsonRows))
            await heard(true)
            return reply
        } catch {
            await heard(false)
            throw error
        }
    }
}

struct Empty: Codable {}

private struct DeviceCall: Encodable {
    let operation: String
    let body: AnyEncodable
    let jsonRows: Bool
}

struct AnyEncodable: Encodable {
    private let encode: (Encoder) throws -> Void
    init(_ value: some Encodable) { encode = value.encode }
    func encode(to encoder: Encoder) throws { try encode(encoder) }
}

extension Failure {
    /// What a failure says to the owner: the apps' words for its reason, else the data center's own.
    static func words(_ failure: Failure) -> String {
        if let reason = failure.reason {
            let key = "mobile.errors.\(reason)"
            let said = t(key)
            if said != key { return said }
        }
        return failure.message.isEmpty ? t("mobile.errors.unknown") : failure.message
    }
}

/// A JSON value passed through as it came, for the web pages' calls.
enum JSON: Encodable {
    case null, bool(Bool), number(NSNumber), string(String), array([JSON]), object([String: JSON])

    init(_ any: Any?) {
        switch any {
        case let v as NSNumber where CFGetTypeID(v) == CFBooleanGetTypeID(): self = .bool(v.boolValue)
        case let v as NSNumber: self = .number(v)
        case let v as String: self = .string(v)
        case let v as [Any]: self = .array(v.map(JSON.init))
        case let v as [String: Any]: self = .object(v.mapValues(JSON.init))
        default: self = .null
        }
    }

    func encode(to encoder: Encoder) throws {
        var c = encoder.singleValueContainer()
        switch self {
        case .null: try c.encodeNil()
        case .bool(let v): try c.encode(v)
        case .number(let v):
            if v.doubleValue == v.doubleValue.rounded(), abs(v.doubleValue) < 1e15 { try c.encode(v.int64Value) } else { try c.encode(v.doubleValue) }
        case .string(let v): try c.encode(v)
        case .array(let v): try c.encode(v)
        case .object(let v): try c.encode(v)
        }
    }
}
