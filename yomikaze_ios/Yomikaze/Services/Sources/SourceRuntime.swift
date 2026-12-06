import Foundation
import SwiftSoup
import WasmKit

// runs a source: its main.wasm is interpreted by WasmKit and gets the functions sources expect
// from the app (std, env, net, html, defaults; canvas and js only answer with errors).
// values cross over as descriptors: numbers that stand for a buffer, a request or html nodes,
// kept here until the source drops them. every call gets a fresh instance on a background
// thread, the network calls inside wait for their answer there.

enum SourceRunError: LocalizedError {
    case message(String)
    case code(Int32)

    var errorDescription: String? {
        switch self {
        case .message(let text):
            return text
        case .code(let code):
            switch code {
            case -2: return tr("This source can't do that.")
            case -3: return tr("The source's website didn't answer.")
            case -4: return tr("The source couldn't read the website.")
            case -5, -6: return tr("This source needs something Yomikaze can't run yet.")
            case -7, -8, -9: return tr("The source couldn't understand the answer.")
            default: return tr("The source ran into a problem.")
            }
        }
    }
}

// settings sources keep

enum SourceValue: Codable, Equatable, Sendable {
    case bool(Bool)
    case int(Int32)
    case float(Float)
    case text(String)
    case list([String])
    case data([UInt8])

    var encoded: [UInt8] {
        var w = PostcardWriter()
        switch self {
        case .bool(let value): w.bool(value)
        case .int(let value): w.i32(value)
        case .float(let value): w.f32(value)
        case .text(let value): w.string(value)
        case .list(let value): w.strings(value)
        case .data(let value): return value
        }
        return w.bytes
    }

    init?(json: Any) {
        switch json {
        case let number as NSNumber where CFGetTypeID(number) == CFBooleanGetTypeID():
            self = .bool(number.boolValue)
        case let number as NSNumber:
            if number.doubleValue == number.doubleValue.rounded() && abs(number.doubleValue) < 2_000_000_000 {
                self = .int(number.int32Value)
            } else {
                self = .float(number.floatValue)
            }
        case let text as String:
            self = .text(text)
        case let list as [Any]:
            self = .list(list.compactMap { $0 as? String })
        default:
            return nil
        }
    }
}

enum SourceDefaults {
    private static let lock = NSLock()
    nonisolated(unsafe) private static var cache: [String: [String: SourceValue]] = [:]

    private static func file(_ source: InstalledSource) -> URL {
        SourceManager.directory(for: source.id).appendingPathComponent("defaults.json")
    }

    // the stored settings of a source, its own defaults filled in for what was never set
    static func values(_ source: InstalledSource) -> [String: SourceValue] {
        lock.lock()
        defer { lock.unlock() }
        if let found = cache[source.id] {
            return found
        }
        var values = SourceManager.declaredDefaults(source)
        if let data = try? Data(contentsOf: file(source)),
           let saved = try? JSONDecoder().decode([String: SourceValue].self, from: data)
        {
            values.merge(saved) { _, new in new }
        }
        cache[source.id] = values
        return values
    }

    static func set(_ source: InstalledSource, key: String, value: SourceValue?) {
        var current = values(source)
        current[key] = value
        lock.lock()
        cache[source.id] = current
        lock.unlock()
        if let data = try? JSONEncoder().encode(current) {
            try? data.write(to: file(source), options: .atomic)
        }
    }

    static func forget(_ id: String) {
        lock.lock()
        cache[id] = nil
        lock.unlock()
    }
}

// requests

final class SourceRequest: @unchecked Sendable {
    var method = "GET"
    var url: URL?
    var headers: [(String, String)] = []
    var body: Data?
    var response: SourceResponse?
}

struct SourceResponse {
    var status: Int
    var url: String
    var headers: [String: String]
    var data: Data

    func header(_ name: String) -> String? {
        headers.first { $0.key.caseInsensitiveCompare(name) == .orderedSame }?.value
    }
}

private final class Box<T>: @unchecked Sendable {
    var value: T?
}

enum SourceNetwork {
    static let session: URLSession = {
        let configuration = URLSessionConfiguration.default
        configuration.timeoutIntervalForRequest = 30
        configuration.httpCookieStorage = .shared
        configuration.httpShouldSetCookies = true
        configuration.urlCache = nil
        return URLSession(configuration: configuration)
    }()

    private static let lock = NSLock()
    nonisolated(unsafe) private static var limits: [String: (permits: Int, period: TimeInterval, sent: [Date])] = [:]

    static func setLimit(_ source: String, permits: Int, period: TimeInterval) {
        lock.lock()
        limits[source] = (max(1, permits), max(1, period), [])
        lock.unlock()
    }

    private static func waitForTurn(_ source: String) {
        while true {
            lock.lock()
            guard var limit = limits[source] else {
                lock.unlock()
                return
            }
            let now = Date()
            limit.sent.removeAll { now.timeIntervalSince($0) >= limit.period }
            if limit.sent.count < limit.permits {
                limit.sent.append(now)
                limits[source] = limit
                lock.unlock()
                return
            }
            let wait = limit.period - now.timeIntervalSince(limit.sent[0])
            limits[source] = limit
            lock.unlock()
            Thread.sleep(forTimeInterval: min(max(wait, 0.05), 5))
        }
    }

    // runs a request and waits for its answer, only ever on a background thread
    static func perform(_ request: SourceRequest, source: String) -> SourceResponse? {
        guard let url = request.url, !OfflineMode.isForced else { return nil }
        waitForTurn(source)
        var urlRequest = URLRequest(url: url)
        urlRequest.httpMethod = request.method
        urlRequest.httpBody = request.body
        for (key, value) in request.headers {
            urlRequest.setValue(value, forHTTPHeaderField: key)
        }
        if urlRequest.value(forHTTPHeaderField: "User-Agent") == nil {
            urlRequest.setValue(WeebCentral.userAgent, forHTTPHeaderField: "User-Agent")
        }
        if urlRequest.value(forHTTPHeaderField: "Accept-Language") == nil {
            urlRequest.setValue("en-US,en;q=0.9", forHTTPHeaderField: "Accept-Language")
        }
        let semaphore = DispatchSemaphore(value: 0)
        let box = Box<SourceResponse>()
        session.dataTask(with: urlRequest) { data, response, _ in
            if let http = response as? HTTPURLResponse {
                var headers: [String: String] = [:]
                for (key, value) in http.allHeaderFields {
                    headers[String(describing: key)] = String(describing: value)
                }
                box.value = SourceResponse(
                    status: http.statusCode,
                    url: http.url?.absoluteString ?? url.absoluteString,
                    headers: headers,
                    data: data ?? Data()
                )
            }
            semaphore.signal()
        }.resume()
        semaphore.wait()
        return box.value
    }
}

// what descriptors stand for

private enum HostItem {
    case bytes([UInt8])
    case request(SourceRequest)
    case nodes([Node], list: Bool)
}

private final class SourceHost {
    let source: InstalledSource
    var items: [Int32: HostItem] = [:]
    var next: Int32 = 0
    var lastMessage: String?

    init(source: InstalledSource) {
        self.source = source
    }

    func put(_ item: HostItem) -> Int32 {
        next += 1
        items[next] = item
        return next
    }

    func bytes(_ bytes: [UInt8]) -> Int32 {
        put(.bytes(bytes))
    }

    func text(_ text: String?) -> Int32 {
        guard let text else { return Code.noResult }
        return put(.bytes(Array(text.utf8)))
    }

    func nodes(_ rid: Int32) -> (nodes: [Node], list: Bool)? {
        if case .nodes(let nodes, let list) = items[rid] {
            return (nodes, list)
        }
        return nil
    }

    func request(_ rid: Int32) -> SourceRequest? {
        if case .request(let request) = items[rid] {
            return request
        }
        return nil
    }
}

// error codes the sdk understands
private enum Code {
    static let invalidDescriptor: Int32 = -1
    static let invalidString: Int32 = -2
    static let invalidURL: Int32 = -4
    static let invalidHTML: Int32 = -5
    static let invalidQuery: Int32 = -4
    static let noResult: Int32 = -5
    static let missingData: Int32 = -7
    static let missingResponse: Int32 = -8
    static let missingURL: Int32 = -9
    static let requestError: Int32 = -10
    static let notAnImage: Int32 = -12
}

// memory

private func guestMemory(_ caller: borrowing Caller) -> Memory? {
    caller.instance?.exports[memory: "memory"]
}

private func readBytes(_ caller: borrowing Caller, _ pointer: Int32, _ length: Int32) -> [UInt8]? {
    guard pointer >= 0, length >= 0, let memory = guestMemory(caller) else { return nil }
    if length == 0 { return [] }
    return try? memory.withUnsafeBufferPointer(offset: UInt(pointer), count: Int(length)) { Array($0) }
}

private func readText(_ caller: borrowing Caller, _ pointer: Int32, _ length: Int32) -> String? {
    guard let bytes = readBytes(caller, pointer, length) else { return nil }
    return String(bytes: bytes, encoding: .utf8)
}

@discardableResult
private func writeBytes(_ caller: borrowing Caller, _ pointer: Int32, _ bytes: [UInt8]) -> Bool {
    guard pointer >= 0, let memory = guestMemory(caller) else { return false }
    if bytes.isEmpty { return true }
    return (try? memory.withUnsafeMutableBufferPointer(offset: UInt(pointer), count: bytes.count) { buffer in
        buffer.copyBytes(from: bytes)
    }) != nil
}

private extension Array where Element == Value {
    func int(_ index: Int) -> Int32 {
        Int32(bitPattern: self[index].i32)
    }

    func double(_ index: Int) -> Double {
        Double(bitPattern: self[index].f64)
    }
}

private func int(_ value: Int32) -> [Value] {
    [.i32(UInt32(bitPattern: value))]
}

// html

private func kind(of node: Node) -> Int32 {
    switch node {
    case is Document: return 7
    case is Element: return 5
    case is TextNode: return 2
    case is DataNode: return 3
    case is Comment: return 4
    default: return 1
    }
}

private func text(of node: Node, trimmed: Bool = true) -> String {
    if let element = node as? Element {
        return (try? trimmed ? element.text() : element.text(trimAndNormaliseWhitespace: false)) ?? ""
    }
    if let textNode = node as? TextNode {
        return trimmed ? textNode.text().trimmingCharacters(in: .whitespacesAndNewlines) : textNode.getWholeText()
    }
    return ""
}

private func data(of node: Node) -> String {
    if let element = node as? Element { return element.data() }
    if let dataNode = node as? DataNode { return dataNode.getWholeData() }
    if let comment = node as? Comment { return comment.getData() }
    return ""
}

// the functions sources import

private enum SourceImports {
    static func link(_ imports: inout Imports, store: Store, host: SourceHost) {
        func define(_ module: String, _ name: String, _ parameters: [ValueType], _ results: [ValueType], _ body: @escaping Function.Implementation) {
            imports.define(module: module, name: name, Function(store: store, parameters: parameters, results: results, body: body))
        }
        let i32 = ValueType.i32
        let f32 = ValueType.f32
        let f64 = ValueType.f64
        let source = host.source

        // std
        define("std", "destroy", [i32], []) { _, args in
            host.items[args.int(0)] = nil
            return []
        }
        define("std", "buffer_len", [i32], [i32]) { _, args in
            if case .bytes(let bytes) = host.items[args.int(0)] {
                return int(Int32(bytes.count))
            }
            return int(Code.invalidDescriptor)
        }
        define("std", "read_buffer", [i32, i32, i32], [i32]) { caller, args in
            guard case .bytes(let bytes) = host.items[args.int(0)] else { return int(Code.invalidDescriptor) }
            let length = Int(args.int(2))
            guard length >= 0, length <= bytes.count else { return int(-2) }
            return int(writeBytes(caller, args.int(1), Array(bytes[0..<length])) ? 0 : -3)
        }
        define("std", "current_date", [], [f64]) { _, _ in
            [.f64(Date().timeIntervalSince1970.bitPattern)]
        }
        define("std", "utc_offset", [], [.i64]) { _, _ in
            [.i64(UInt64(bitPattern: Int64(TimeZone.current.secondsFromGMT())))]
        }
        define("std", "parse_date", [i32, i32, i32, i32, i32, i32, i32, i32], [f64]) { caller, args in
            let failed: [Value] = [.f64(Double(-5).bitPattern)]
            guard let text = readText(caller, args.int(0), args.int(1)),
                  let format = readText(caller, args.int(2), args.int(3))
            else { return failed }
            let locale = args.int(5) > 0 ? readText(caller, args.int(4), args.int(5)) : nil
            let zone = args.int(7) > 0 ? readText(caller, args.int(6), args.int(7)) : nil
            let formatter = DateFormatter()
            formatter.locale = Locale(identifier: locale ?? "en_US_POSIX")
            formatter.dateFormat = format
            let utc = TimeZone(identifier: "UTC")
            if let name = zone {
                formatter.timeZone = name == "current" ? TimeZone.current : (TimeZone(identifier: name) ?? TimeZone(abbreviation: name) ?? utc)
            } else {
                formatter.timeZone = utc
            }
            formatter.isLenient = true
            guard let date = formatter.date(from: text.trimmingCharacters(in: .whitespacesAndNewlines)) else { return failed }
            return [.f64(date.timeIntervalSince1970.bitPattern)]
        }

        // env
        define("env", "abort", [], []) { _, _ in
            AppLog.warn("\(source.id) stopped: \(host.lastMessage ?? "")")
            return []
        }
        define("env", "print", [i32, i32], []) { caller, args in
            if let bytes = readBytes(caller, args.int(0), args.int(1)) {
                let text = String(decoding: bytes, as: UTF8.self)
                host.lastMessage = text
                AppLog.info("[\(source.id)] \(text)")
            }
            return []
        }
        define("env", "sleep", [i32], []) { _, args in
            Thread.sleep(forTimeInterval: TimeInterval(min(max(args.int(0), 0), 30)))
            return []
        }
        define("env", "send_partial_result", [i32], []) { _, _ in [] }

        // net
        define("net", "init", [i32], [i32]) { _, args in
            let request = SourceRequest()
            let methods = ["GET", "POST", "PUT", "HEAD", "DELETE", "PATCH", "OPTIONS", "CONNECT", "TRACE"]
            let index = Int(args.int(0))
            request.method = methods.indices.contains(index) ? methods[index] : "GET"
            return int(host.put(.request(request)))
        }
        define("net", "set_url", [i32, i32, i32], [i32]) { caller, args in
            guard let text = readText(caller, args.int(1), args.int(2)) else { return int(Code.invalidString) }
            guard let request = host.request(args.int(0)) else { return int(Code.invalidDescriptor) }
            let trimmed = text.trimmingCharacters(in: .whitespaces)
            guard let url = URL(string: trimmed) ?? URL(string: trimmed.addingPercentEncoding(withAllowedCharacters: .urlFragmentAllowed) ?? ""),
                  url.scheme != nil
            else { return int(Code.invalidURL) }
            request.url = url
            return int(0)
        }
        define("net", "set_header", [i32, i32, i32, i32, i32], [i32]) { caller, args in
            guard let key = readText(caller, args.int(1), args.int(2)),
                  let value = readText(caller, args.int(3), args.int(4))
            else { return int(Code.invalidString) }
            guard let request = host.request(args.int(0)) else { return int(Code.invalidDescriptor) }
            request.headers.removeAll { $0.0.caseInsensitiveCompare(key) == .orderedSame }
            request.headers.append((key, value))
            return int(0)
        }
        define("net", "set_body", [i32, i32, i32], [i32]) { caller, args in
            guard let body = readBytes(caller, args.int(1), args.int(2)) else { return int(Code.invalidString) }
            guard let request = host.request(args.int(0)) else { return int(Code.invalidDescriptor) }
            request.body = Data(body)
            return int(0)
        }
        define("net", "set_timeout", [i32, f64], [i32]) { _, args in
            int(host.request(args.int(0)) == nil ? Code.invalidDescriptor : 0)
        }
        define("net", "set_rate_limit", [i32, i32, i32], []) { _, args in
            let unit: TimeInterval = args.int(2) == 1 ? 60 : (args.int(2) == 2 ? 3600 : 1)
            SourceNetwork.setLimit(source.id, permits: Int(args.int(0)), period: TimeInterval(max(args.int(1), 1)) * unit)
            return []
        }
        define("net", "send", [i32], [i32]) { _, args in
            guard let request = host.request(args.int(0)) else { return int(Code.invalidDescriptor) }
            guard request.url != nil else { return int(Code.missingURL) }
            guard let response = SourceNetwork.perform(request, source: source.id) else { return int(Code.requestError) }
            request.response = response
            return int(0)
        }
        define("net", "send_all", [i32, i32], [i32]) { caller, args in
            let count = Int(max(args.int(1), 0))
            guard let raw = readBytes(caller, args.int(0), Int32(count * 4)) else { return int(Code.invalidDescriptor) }
            let rids: [Int32] = (0..<count).map { index in
                let at = index * 4
                return Int32(bitPattern: littleEndian32(raw, at))
            }
            let requests = rids.map { host.request($0) }
            let codes = Box<[Int32]>()
            codes.value = Array(repeating: 0, count: count)
            let lock = NSLock()
            DispatchQueue.concurrentPerform(iterations: count) { index in
                var code: Int32 = 0
                if let request = requests[index] {
                    if let response = SourceNetwork.perform(request, source: source.id) {
                        request.response = response
                    } else {
                        code = Code.requestError
                    }
                } else {
                    code = Code.invalidDescriptor
                }
                lock.lock()
                codes.value?[index] = code
                lock.unlock()
            }
            let results = codes.value ?? []
            if results.allSatisfy({ $0 == 0 }) {
                return int(0)
            }
            var out: [UInt8] = []
            for (rid, code) in zip(rids, results) {
                withUnsafeBytes(of: (code == 0 ? rid : code).littleEndian) { out.append(contentsOf: $0) }
            }
            writeBytes(caller, args.int(0), out)
            return int(Code.requestError)
        }
        func response(_ rid: Int32) -> Result<SourceResponse, SourceRunError> {
            guard let request = host.request(rid) else { return .failure(.code(Code.invalidDescriptor)) }
            guard let response = request.response else { return .failure(.code(Code.missingResponse)) }
            return .success(response)
        }
        func failure(_ error: SourceRunError) -> [Value] {
            if case .code(let code) = error { return int(code) }
            return int(-1)
        }
        define("net", "data_len", [i32], [i32]) { _, args in
            switch response(args.int(0)) {
            case .success(let found): return int(Int32(found.data.count))
            case .failure(let error): return failure(error)
            }
        }
        define("net", "read_data", [i32, i32, i32], [i32]) { caller, args in
            switch response(args.int(0)) {
            case .success(let found):
                let size = min(Int(max(args.int(2), 0)), found.data.count)
                return int(writeBytes(caller, args.int(1), Array(found.data.prefix(size))) ? 0 : -11)
            case .failure(let error):
                return failure(error)
            }
        }
        define("net", "get_image", [i32], [i32]) { _, _ in int(Code.notAnImage) }
        define("net", "get_status_code", [i32], [i32]) { _, args in
            switch response(args.int(0)) {
            case .success(let found): return int(Int32(found.status))
            case .failure(let error): return failure(error)
            }
        }
        define("net", "get_url", [i32], [i32]) { _, args in
            guard let request = host.request(args.int(0)) else { return int(Code.invalidDescriptor) }
            guard let url = request.response?.url ?? request.url?.absoluteString else { return int(Code.missingURL) }
            return int(host.text(url))
        }
        define("net", "get_header", [i32, i32, i32], [i32]) { caller, args in
            guard let key = readText(caller, args.int(1), args.int(2)) else { return int(Code.invalidString) }
            switch response(args.int(0)) {
            case .success(let found):
                guard let value = found.header(key) else { return int(Code.missingData) }
                return int(host.text(value))
            case .failure(let error):
                return failure(error)
            }
        }
        define("net", "html", [i32], [i32]) { _, args in
            switch response(args.int(0)) {
            case .success(let found):
                let html = String(decoding: found.data, as: UTF8.self)
                guard !html.isEmpty, let document = try? SwiftSoup.parse(html, found.url) else { return int(Code.invalidHTML) }
                return int(host.put(.nodes([document], list: false)))
            case .failure(let error):
                return failure(error)
            }
        }

        linkHTML(&imports, store: store, host: host)

        // defaults
        define("defaults", "get", [i32, i32], [i32]) { caller, args in
            guard let key = readText(caller, args.int(0), args.int(1)) else { return int(-1) }
            guard let value = SourceDefaults.values(source)[key] else { return int(-2) }
            return int(host.bytes(value.encoded))
        }
        define("defaults", "set", [i32, i32, i32, i32], [i32]) { caller, args in
            guard let key = readText(caller, args.int(0), args.int(1)) else { return int(-1) }
            let kind = args.int(2)
            if kind == 6 {
                SourceDefaults.set(source, key: key, value: nil)
                return int(0)
            }
            guard let head = readBytes(caller, args.int(3), 4) else { return int(-2) }
            let total = Int32(bitPattern: littleEndian32(head, 0))
            guard let bytes = readBytes(caller, args.int(3) + 8, total - 8) else { return int(-2) }
            var reader = PostcardReader(bytes)
            let value: SourceValue?
            switch kind {
            case 0: value = .data(bytes)
            case 1: value = (try? reader.bool()).map { .bool($0) }
            case 2: value = (try? reader.i32()).map { .int($0) }
            case 3: value = (try? reader.f32()).map { .float($0) }
            case 4: value = (try? reader.string()).map { .text($0) }
            case 5: value = (try? reader.list { try $0.string() }).map { .list($0) }
            default: value = nil
            }
            guard let value else { return int(-4) }
            SourceDefaults.set(source, key: key, value: value)
            return int(0)
        }

        // drawing and javascript aren't available here: the calls fail and the source carries on without them
        let failing: [(String, String, [ValueType], [ValueType])] = [
            ("canvas", "new_context", [f32, f32], [i32]),
            ("canvas", "set_transform", [i32, f32, f32, f32, f32, f32], [i32]),
            ("canvas", "copy_image", [i32, i32, f32, f32, f32, f32, f32, f32, f32, f32], [i32]),
            ("canvas", "draw_image", [i32, i32, f32, f32, f32, f32], [i32]),
            ("canvas", "fill", [i32, i32, f32, f32, f32, f32], [i32]),
            ("canvas", "stroke", [i32, i32, i32], [i32]),
            ("canvas", "draw_text", [i32, i32, i32, f32, f32, f32, i32, f32, f32, f32, f32], [i32]),
            ("canvas", "get_image", [i32], [i32]),
            ("canvas", "new_image", [i32, i32], [i32]),
            ("canvas", "get_image_data", [i32], [i32]),
            ("canvas", "get_image_width", [i32], [f32]),
            ("canvas", "get_image_height", [i32], [f32]),
            ("canvas", "system_font", [i32], [i32]),
            ("js", "context_create", [], [i32]),
            ("js", "context_eval", [i32, i32, i32], [i32]),
            ("js", "webview_create", [], [i32]),
            ("js", "webview_load", [i32, i32], [i32]),
            ("js", "webview_load_html", [i32, i32, i32, i32, i32], [i32]),
            ("js", "webview_wait_for_load", [i32], [i32]),
            ("js", "webview_eval", [i32, i32, i32], [i32]),
            ("js", "webview_add_user_script", [i32, i32, i32, i32, i32], [i32]),
        ]
        for (module, name, parameters, results) in failing {
            define(module, name, parameters, results) { _, _ in
                results.first == f32 ? [.f32(Float(0).bitPattern)] : int(-1)
            }
        }
    }

    static func linkHTML(_ imports: inout Imports, store: Store, host: SourceHost) {
        func define(_ name: String, _ parameters: [ValueType], _ body: @escaping Function.Implementation) {
            imports.define(module: "html", name: name, Function(store: store, parameters: parameters, results: [.i32], body: body))
        }
        let i32 = ValueType.i32
        let sourceID = host.source.id

        func parse(_ caller: borrowing Caller, _ args: [Value], fragment: Bool) -> [Value] {
            guard let bytes = readBytes(caller, args.int(0), args.int(1)) else { return int(Code.invalidString) }
            let base = args.int(3) > 0 ? (readText(caller, args.int(2), args.int(3)) ?? "") : ""
            let html = String(decoding: bytes, as: UTF8.self)
            let parsed: Document?
            if fragment {
                parsed = try? SwiftSoup.parseBodyFragment(html, base)
            } else {
                parsed = try? SwiftSoup.parse(html, base)
            }
            guard let document = parsed else { return int(Code.invalidHTML) }
            return int(host.put(.nodes([document], list: false)))
        }
        define("parse", [i32, i32, i32, i32]) { caller, args in parse(caller, args, fragment: false) }
        define("parse_fragment", [i32, i32, i32, i32]) { caller, args in parse(caller, args, fragment: true) }
        define("escape", [i32, i32]) { caller, args in
            guard let text = readText(caller, args.int(0), args.int(1)) else { return int(Code.invalidString) }
            return int(host.text(Entities.escape(text)))
        }
        define("unescape", [i32, i32]) { caller, args in
            guard let text = readText(caller, args.int(0), args.int(1)) else { return int(Code.invalidString) }
            return int(host.text((try? Entities.unescape(text)) ?? text))
        }
        define("kind", [i32]) { _, args in
            switch host.items[args.int(0)] {
            case .nodes(let nodes, let list)?:
                return int(list ? 6 : nodes.first.map(kind(of:)) ?? 0)
            case .some:
                return int(0)
            case nil:
                return int(Code.invalidDescriptor)
            }
        }

        // lists
        define("size", [i32]) { _, args in
            guard let found = host.nodes(args.int(0)) else { return int(Code.invalidDescriptor) }
            return int(Int32(found.nodes.count))
        }
        define("get", [i32, i32]) { _, args in
            guard let found = host.nodes(args.int(0)) else { return int(Code.invalidDescriptor) }
            let index = Int(args.int(1))
            guard found.nodes.indices.contains(index) else { return int(Code.noResult) }
            return int(host.put(.nodes([found.nodes[index]], list: false)))
        }
        define("first", [i32]) { _, args in
            guard let found = host.nodes(args.int(0)) else { return int(Code.invalidDescriptor) }
            guard let node = found.nodes.first else { return int(Code.noResult) }
            return int(host.put(.nodes([node], list: false)))
        }
        define("last", [i32]) { _, args in
            guard let found = host.nodes(args.int(0)) else { return int(Code.invalidDescriptor) }
            guard let node = found.nodes.last else { return int(Code.noResult) }
            return int(host.put(.nodes([node], list: false)))
        }

        // finding
        func select(_ caller: borrowing Caller, _ args: [Value], first: Bool) -> [Value] {
            guard let query = readText(caller, args.int(1), args.int(2)) else { return int(Code.invalidString) }
            guard let found = host.nodes(args.int(0)) else { return int(Code.invalidDescriptor) }
            var results: [Node] = []
            var seen = Set<ObjectIdentifier>()
            for case let element as Element in found.nodes {
                do {
                    for match in try element.select(query).array() where seen.insert(ObjectIdentifier(match)).inserted {
                        results.append(match)
                    }
                } catch {
                    AppLog.warn("[\(sourceID)] selector \(query): \(error)")
                    return int(Code.invalidQuery)
                }
            }
            if first {
                guard let match = results.first else { return int(Code.noResult) }
                return int(host.put(.nodes([match], list: false)))
            }
            return int(host.put(.nodes(results, list: true)))
        }
        define("select", [i32, i32, i32]) { caller, args in select(caller, args, first: false) }
        define("select_first", [i32, i32, i32]) { caller, args in select(caller, args, first: true) }

        // moving around
        func step(_ args: [Value], _ move: (Node) -> Node?) -> [Value] {
            guard let node = host.nodes(args.int(0))?.nodes.first else { return int(Code.invalidDescriptor) }
            guard let found = move(node) else { return int(Code.noResult) }
            return int(host.put(.nodes([found], list: false)))
        }
        define("parent", [i32]) { _, args in step(args) { $0.parent() } }
        define("next", [i32]) { _, args in
            step(args) { node in
                if let element = node as? Element { return (try? element.nextElementSibling()) ?? nil }
                return node.nextSibling()
            }
        }
        define("previous", [i32]) { _, args in
            step(args) { node in
                if let element = node as? Element { return (try? element.previousElementSibling()) ?? nil }
                return node.previousSibling()
            }
        }
        func list(_ args: [Value], _ read: (Node) -> [Node]) -> [Value] {
            guard let node = host.nodes(args.int(0))?.nodes.first else { return int(Code.invalidDescriptor) }
            return int(host.put(.nodes(read(node), list: true)))
        }
        define("children", [i32]) { _, args in list(args) { ($0 as? Element)?.children().array() ?? [] } }
        define("siblings", [i32]) { _, args in list(args) { ($0 as? Element)?.siblingElements().array() ?? [] } }
        define("child_nodes", [i32]) { _, args in list(args) { $0.getChildNodes() } }

        // reading
        func joined(_ args: [Value], _ separator: String, _ read: (Node) -> String) -> [Value] {
            guard let found = host.nodes(args.int(0)) else { return int(Code.invalidDescriptor) }
            return int(host.text(found.nodes.map(read).joined(separator: separator)))
        }
        define("text", [i32]) { _, args in joined(args, " ") { text(of: $0) } }
        define("untrimmed_text", [i32]) { _, args in joined(args, " ") { text(of: $0, trimmed: false) } }
        define("html", [i32]) { _, args in joined(args, "\n") { ((try? ($0 as? Element)?.html()) ?? nil) ?? "" } }
        define("outer_html", [i32]) { _, args in joined(args, "\n") { (try? $0.outerHtml()) ?? "" } }
        define("own_text", [i32]) { _, args in joined(args, " ") { ($0 as? Element)?.ownText() ?? "" } }
        define("data", [i32]) { _, args in joined(args, "") { data(of: $0) } }
        func single(_ args: [Value], _ read: (Node) -> String?) -> [Value] {
            guard let node = host.nodes(args.int(0))?.nodes.first else { return int(Code.invalidDescriptor) }
            return int(host.text(read(node)))
        }
        define("id", [i32]) { _, args in single(args) { ($0 as? Element)?.id() } }
        define("class_name", [i32]) { _, args in single(args) { (try? ($0 as? Element)?.className()) ?? nil } }
        define("tag_name", [i32]) { _, args in single(args) { ($0 as? Element)?.tagName() } }
        define("base_uri", [i32]) { _, args in single(args) { $0.getBaseUri() } }
        define("attr", [i32, i32, i32]) { caller, args in
            guard let key = readText(caller, args.int(1), args.int(2)) else { return int(Code.invalidString) }
            guard let found = host.nodes(args.int(0)) else { return int(Code.invalidDescriptor) }
            for node in found.nodes where node.hasAttr(key) {
                if let value = try? node.attr(key) {
                    return int(host.text(value))
                }
            }
            return int(Code.noResult)
        }
        define("has_attr", [i32, i32, i32]) { caller, args in
            guard let key = readText(caller, args.int(1), args.int(2)), let found = host.nodes(args.int(0)) else { return int(0) }
            return int(found.nodes.contains { $0.hasAttr(key) } ? 1 : 0)
        }
        define("has_class", [i32, i32, i32]) { caller, args in
            guard let name = readText(caller, args.int(1), args.int(2)), let found = host.nodes(args.int(0)) else { return int(0) }
            return int(found.nodes.contains { ($0 as? Element)?.hasClass(name) ?? false } ? 1 : 0)
        }

        // changing
        define("remove", [i32]) { _, args in
            guard let found = host.nodes(args.int(0)) else { return int(Code.invalidDescriptor) }
            for node in found.nodes {
                try? node.remove()
            }
            return int(0)
        }
        define("set_text", [i32, i32, i32]) { caller, args in
            guard let text = readText(caller, args.int(1), args.int(2)) else { return int(Code.invalidString) }
            guard let found = host.nodes(args.int(0)) else { return int(Code.invalidDescriptor) }
            for case let element as Element in found.nodes {
                _ = try? element.text(text)
            }
            return int(0)
        }
    }
}

// running

final class SourceRunner {
    private let host: SourceHost
    private let store: Store
    private let instance: Instance

    init(_ source: InstalledSource) throws {
        let module = try SourceManager.module(for: source)
        store = Store(engine: Engine())
        host = SourceHost(source: source)
        var imports = Imports()
        SourceImports.link(&imports, store: store, host: host)
        do {
            instance = try module.instantiate(store: store, imports: imports)
        } catch {
            AppLog.warn("\(source.id): \(error)")
            throw SourceRunError.message(tr("This source needs something Yomikaze can't run yet."))
        }
        if let start = instance.exports[function: "start"] {
            do {
                _ = try start.invoke([])
            } catch {
                throw trap(error)
            }
        }
    }

    func exports(_ name: String) -> Bool {
        instance.exports[function: name] != nil
    }

    private func trap(_ error: Error) -> SourceRunError {
        AppLog.warn("\(host.source.id): \(error)")
        if let message = host.lastMessage, !message.isEmpty {
            return .message(message)
        }
        return .code(0)
    }

    private func put(_ bytes: [UInt8]) -> Int32 {
        host.bytes(bytes)
    }

    // what an exported function handed back: a buffer with its length up front, or an error
    private func call(_ name: String, _ arguments: [Int32]) throws -> [UInt8] {
        guard let function = instance.exports[function: name] else { throw SourceRunError.code(-2) }
        let results: [Value]
        do {
            results = try function.invoke(arguments.map { .i32(UInt32(bitPattern: $0)) })
        } catch {
            throw trap(error)
        }
        let pointer = Int32(bitPattern: results.first?.i32 ?? 0)
        guard pointer >= 0 else { throw SourceRunError.code(pointer) }
        guard let memory = instance.exports[memory: "memory"] else { throw SourceRunError.code(-9) }
        func int(at offset: Int) throws -> Int32 {
            try memory.withUnsafeBufferPointer(offset: UInt(Int(pointer) + offset), count: 4) { buffer in
                Int32(bitPattern: littleEndian32(Array(buffer), 0))
            }
        }
        defer {
            _ = try? instance.exports[function: "free_result"]?.invoke([.i32(UInt32(bitPattern: pointer))])
        }
        let length = try int(at: 0)
        if length == -1 {
            let total = Int(try int(at: 8))
            let message = try memory.withUnsafeBufferPointer(offset: UInt(Int(pointer) + 12), count: max(total - 12, 0)) { String(decoding: $0, as: UTF8.self) }
            throw message.isEmpty ? SourceRunError.code(-1) : SourceRunError.message(message)
        }
        return try memory.withUnsafeBufferPointer(offset: UInt(Int(pointer) + 8), count: max(Int(length) - 8, 0)) { Array($0) }
    }

    // filters are a postcard list of filter values, [0] is none
    func search(_ query: String?, page: Int, filters encoded: [UInt8] = [0]) throws -> SourceMangaPage {
        let trimmed = query?.trimmingCharacters(in: .whitespaces) ?? ""
        let queryRID = trimmed.isEmpty ? -1 : put(Array(trimmed.utf8))
        let filters = put(encoded)
        var reader = PostcardReader(try call("get_search_manga_list", [queryRID, Int32(page), filters]))
        return try SourceMangaPage.read(&reader)
    }

    func listing(_ listing: SourceListing, page: Int) throws -> SourceMangaPage {
        var reader = PostcardReader(try call("get_manga_list", [put(listing.encoded), Int32(page)]))
        return try SourceMangaPage.read(&reader)
    }

    func update(_ manga: SourceManga, details: Bool, chapters: Bool) throws -> SourceManga {
        var reader = PostcardReader(try call("get_manga_update", [put(manga.encoded), details ? 1 : 0, chapters ? 1 : 0]))
        return try SourceManga.read(&reader)
    }

    func pages(_ manga: SourceManga, chapter: SourceChapter) throws -> [SourcePage] {
        var reader = PostcardReader(try call("get_page_list", [put(manga.encoded), put(chapter.encoded)]))
        return try reader.list { try SourcePage.read(&$0) }
    }

    // the request the source wants an image fetched with
    func imageRequest(_ url: String, context: [String: String]?) throws -> SourceRequest {
        var w = PostcardWriter()
        w.string(url)
        let urlRID = put(w.bytes)
        var contextRID: Int32 = -1
        if let context {
            var c = PostcardWriter()
            c.varint(UInt64(context.count))
            for (key, value) in context {
                c.string(key)
                c.string(value)
            }
            contextRID = put(c.bytes)
        }
        var reader = PostcardReader(try call("get_image_request", [urlRID, contextRID]))
        let rid = try reader.i32()
        guard let request = host.request(rid) else { throw SourceRunError.code(-9) }
        return request
    }
}
