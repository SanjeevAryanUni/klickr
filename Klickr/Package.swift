// swift-tools-version: 5.9
import PackageDescription

let package = Package(
    name: "Klickr",
    platforms: [
        .macOS(.v13)
    ],
    products: [
        .executable(
            name: "Klickr",
            targets: ["KlickrApp"]
        )
    ],
    targets: [
        .target(
            name: "KlickrCore",
            path: "Sources/KlickrCore",
            resources: [
                .copy("Resources")
            ],
            linkerSettings: [
                .linkedFramework("AVFoundation"),
                .linkedFramework("Carbon"),
                .linkedFramework("CoreAudio"),
                .linkedFramework("IOKit"),
                .linkedFramework("ServiceManagement")
            ]
        ),
        .executableTarget(
            name: "KlickrApp",
            dependencies: ["KlickrCore"],
            path: "Sources/KlickrApp"
        ),
        .testTarget(
            name: "KlickrTests",
            dependencies: ["KlickrCore"],
            path: "Tests/KlickrTests"
        )
    ]
)
