// swift-tools-version: 6.2
import PackageDescription

let package = Package(
    name: "Strata",
    platforms: [.macOS(.v26)],
    targets: [
        .target(name: "StrataKit", swiftSettings: [.defaultIsolation(MainActor.self)]),
        .executableTarget(
            name: "Strata",
            dependencies: ["StrataKit"],
            swiftSettings: [.defaultIsolation(MainActor.self)]
        ),
        .testTarget(
            name: "StrataKitTests",
            dependencies: ["StrataKit"],
            swiftSettings: [.defaultIsolation(MainActor.self)]
        ),
    ]
)
