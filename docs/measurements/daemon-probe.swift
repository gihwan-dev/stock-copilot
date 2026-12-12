import Darwin
import Foundation
import LocalAuthentication
import Security
import ServiceManagement

let probeService = "dev.stockcopilot.probe.item-228"
let probeAccount = "probe-only"

func stamp() -> String {
    let formatter = ISO8601DateFormatter()
    formatter.formatOptions = [.withInternetDateTime, .withFractionalSeconds]
    return formatter.string(from: Date())
}

func say(_ line: String) {
    print("\(stamp()) pid=\(getpid()) ppid=\(getppid()) \(line)")
    fflush(stdout)
}

func statusText(_ status: OSStatus) -> String {
    let message = (SecCopyErrorMessageString(status, nil) as String?) ?? "?"
    return "status=\(status) (\(message))"
}

@available(macOS, deprecated: 10.10)
func setInteraction(_ allowed: Bool) {
    _ = SecKeychainSetUserInteractionAllowed(allowed)
}

func baseQuery() -> [String: Any] {
    [
        kSecClass as String: kSecClassGenericPassword,
        kSecAttrService as String: probeService,
        kSecAttrAccount as String: probeAccount,
    ]
}

func keychainWrite() {
    SecItemDelete(baseQuery() as CFDictionary)
    var query = baseQuery()
    query[kSecValueData as String] = Data("probe-value-\(UUID().uuidString)".utf8)
    say("kc-write \(statusText(SecItemAdd(query as CFDictionary, nil)))")
}

func keychainRead(interactive: Bool) {
    setInteraction(interactive)
    var query = baseQuery()
    query[kSecReturnData as String] = true
    query[kSecMatchLimit as String] = kSecMatchLimitOne
    var result: CFTypeRef?
    let status = SecItemCopyMatching(query as CFDictionary, &result)
    let length = (result as? Data)?.count ?? 0
    let mode = interactive ? "ui-allowed" : "ui-forbidden"
    say("kc-read mode=\(mode) \(statusText(status)) bytes=\(length)")
}

func keychainDelete() {
    setInteraction(true)
    say("kc-delete \(statusText(SecItemDelete(baseQuery() as CFDictionary)))")
}

func touchID(reason: String, evaluate: Bool) {
    let context = LAContext()
    var error: NSError?
    let policy = LAPolicy.deviceOwnerAuthentication
    let available = context.canEvaluatePolicy(policy, error: &error)
    say("la-can-evaluate available=\(available) error=\(error.map { "\($0.code) \($0.localizedDescription)" } ?? "none") biometry=\(context.biometryType.rawValue)")
    guard evaluate, available else { return }
    let done = DispatchSemaphore(value: 0)
    let started = Date()
    context.evaluatePolicy(policy, localizedReason: reason) { success, failure in
        let elapsed = String(format: "%.1f", Date().timeIntervalSince(started))
        let detail = failure.map { "\(($0 as NSError).code) \($0.localizedDescription)" } ?? "none"
        say("la-evaluate success=\(success) error=\(detail) seconds=\(elapsed)")
        done.signal()
    }
    if done.wait(timeout: .now() + 180) == .timedOut {
        say("la-evaluate timed-out-after=180s")
    }
}

func napProbe(intervalSeconds: Double, minutes: Double) {
    let end = Date().addingTimeInterval(minutes * 60)
    var expected = Date().addingTimeInterval(intervalSeconds)
    var worst = 0.0
    var ticks = 0
    var late = 0
    while Date() < end {
        let wait = max(0, expected.timeIntervalSinceNow)
        Thread.sleep(forTimeInterval: wait)
        let lateness = Date().timeIntervalSince(expected)
        ticks += 1
        worst = max(worst, lateness)
        if lateness > 1.0 { late += 1 }
        say(String(format: "nap-tick n=%d lateness_s=%.3f", ticks, lateness))
        expected = expected.addingTimeInterval(intervalSeconds)
        if expected < Date() { expected = Date().addingTimeInterval(intervalSeconds) }
    }
    say(String(format: "nap-summary ticks=%d late_over_1s=%d worst_s=%.3f", ticks, late, worst))
}

func smAgent(_ plistName: String, action: String) {
    let service = SMAppService.agent(plistName: plistName)
    switch action {
    case "register":
        do {
            try service.register()
            say("sm-register ok status=\(service.status.rawValue)")
        } catch {
            say("sm-register failed \((error as NSError).code) \(error.localizedDescription) status=\(service.status.rawValue)")
        }
    case "unregister":
        do {
            try service.unregister()
            say("sm-unregister ok status=\(service.status.rawValue)")
        } catch {
            say("sm-unregister failed \((error as NSError).code) \(error.localizedDescription)")
        }
    default:
        say("sm-status status=\(service.status.rawValue)")
    }
}

func identity() {
    var code: SecCode?
    SecCodeCopySelf([], &code)
    var staticCode: SecStaticCode?
    if let code { SecCodeCopyStaticCode(code, [], &staticCode) }
    var info: CFDictionary?
    if let staticCode {
        SecCodeCopySigningInformation(staticCode, SecCSFlags(rawValue: kSecCSSigningInformation), &info)
    }
    let dict = (info as? [String: Any]) ?? [:]
    let identifier = dict[kSecCodeInfoIdentifier as String] as? String ?? "?"
    let team = dict[kSecCodeInfoTeamIdentifier as String] as? String ?? "none"
    let cdhash = (dict[kSecCodeInfoUnique as String] as? Data)?.map { String(format: "%02x", $0) }.joined() ?? "?"
    say("identity path=\(CommandLine.arguments[0]) identifier=\(identifier) team=\(team) cdhash=\(cdhash.prefix(16))")
}

let args = Array(CommandLine.arguments.dropFirst())
identity()
switch args.first ?? "" {
case "kc-write": keychainWrite()
case "kc-read": keychainRead(interactive: args.dropFirst().first == "ui")
case "kc-delete": keychainDelete()
case "la-check": touchID(reason: "", evaluate: false)
case "la-evaluate": touchID(reason: args.dropFirst().first ?? "실측: 데몬에서 본인 확인 창이 뜨는지", evaluate: true)
case "nap":
    napProbe(
        intervalSeconds: Double(args.dropFirst().first ?? "30") ?? 30,
        minutes: Double(args.dropFirst(2).first ?? "60") ?? 60
    )
case "sm": smAgent(args.dropFirst().first ?? "dev.stockcopilot.probe228.sm.plist", action: args.dropFirst(2).first ?? "status")
case "sequence":
    keychainRead(interactive: false)
    touchID(reason: "", evaluate: false)
default:
    say("usage: kc-write | kc-read [ui] | kc-delete | la-check | la-evaluate [reason] | nap <interval_s> <minutes> | sm <plist> register|unregister|status | sequence")
}
