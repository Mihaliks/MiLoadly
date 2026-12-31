import Foundation
import CryptoKit

// The public key is pinned in the updater too. The private key never leaves the signing Mac.
let source = URL(fileURLWithPath: CommandLine.arguments[1])
let raw = try String(contentsOf: source, encoding: .utf8).trimmingCharacters(in: .whitespacesAndNewlines)
guard let bytes = Data(base64Encoded: raw) else { exit(1) }
let key = try Curve25519.Signing.PrivateKey(rawRepresentation: bytes)
guard key.publicKey.rawRepresentation.base64EncodedString() == "SvAqpcItHCTMfC950dtSitk0jPUBgEF2uxV3cmhefPw=" else { exit(1) }
for path in CommandLine.arguments.dropFirst(2) {
    let archive = try Data(contentsOf: URL(fileURLWithPath: path))
    let signature = try key.signature(for: archive)
    guard key.publicKey.isValidSignature(signature, for: archive) else { exit(1) }
    try signature.base64EncodedData().write(to: URL(fileURLWithPath: path + ".sig"), options: .withoutOverwriting)
}
