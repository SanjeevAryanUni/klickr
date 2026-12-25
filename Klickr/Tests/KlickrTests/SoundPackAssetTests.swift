import XCTest
import Foundation
@testable import KlickrCore

final class SoundPackAssetTests: XCTestCase {
    private let expectedSampleRate: UInt32 = 44_100
    private let expectedChannels: UInt16 = 2
    private let expectedBitsPerSample: UInt16 = 16
    private let maxClippedThreshold: Int32 = 32_760
    private let maxLeadSilenceMs: Double = 1.5

    func testAllBuiltInPacksSchemaMetadataAndLicenses() throws {
        let packs = SoundPackLoader.shared.loadBuiltInPacks()
        XCTAssertGreaterThanOrEqual(packs.count, 8, "Expected at least 8 built-in sound packs, found \(packs.count)")

        var seenIds = Set<String>()
        for pack in packs {
            XCTAssertEqual(pack.schemaVersion, 2, "Pack \(pack.id) must use schemaVersion 2")
            XCTAssertFalse(pack.id.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
            XCTAssertTrue(seenIds.insert(pack.id).inserted, "Duplicate pack id: \(pack.id)")
            XCTAssertFalse(pack.name.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty, "Empty name in \(pack.id)")
            XCTAssertFalse(pack.type.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty, "Empty type in \(pack.id)")
            XCTAssertFalse(pack.description.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty, "Empty description in \(pack.id)")
            XCTAssertFalse(pack.author.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty, "Empty author in \(pack.id)")
            XCTAssertFalse((pack.license ?? "").trimmingCharacters(in: .whitespacesAndNewlines).isEmpty, "Missing license field in \(pack.id)")

            let dirURL = try XCTUnwrap(pack.directoryURL, "Pack \(pack.id) missing directoryURL")
            let licenseURL = dirURL.appendingPathComponent("LICENSE")
            XCTAssertTrue(
                FileManager.default.fileExists(atPath: licenseURL.path),
                "Pack \(pack.id) is missing per-pack LICENSE file at \(licenseURL.path)"
            )
            let licenseText = try String(contentsOf: licenseURL, encoding: .utf8)
            XCTAssertGreaterThan(
                licenseText.trimmingCharacters(in: .whitespacesAndNewlines).count,
                20,
                "Pack \(pack.id) LICENSE file looks empty"
            )
        }
    }

    func testAllBuiltInPacksHaveNoMissingOrOrphanWAVs() throws {
        let packs = SoundPackLoader.shared.loadBuiltInPacks()
        XCTAssertFalse(packs.isEmpty)

        let fm = FileManager.default
        for pack in packs {
            let dirURL = try XCTUnwrap(pack.directoryURL, "Pack \(pack.id) missing directoryURL").standardizedFileURL
            let sounds = try XCTUnwrap(pack.sounds, "Pack \(pack.id) missing schema v2 sounds dictionary")

            var referencedRelPaths = Set<String>()
            for (groupName, relPaths) in sounds.press {
                XCTAssertFalse(relPaths.isEmpty, "Pack \(pack.id) press group '\(groupName)' is empty")
                for rel in relPaths {
                    let fullURL = dirURL.appendingPathComponent(rel).standardizedFileURL
                    XCTAssertTrue(
                        fullURL.path.hasPrefix(dirURL.path + "/"),
                        "Pack \(pack.id) press path escapes pack directory: \(rel)"
                    )
                    XCTAssertTrue(
                        fm.fileExists(atPath: fullURL.path),
                        "Pack \(pack.id) missing press WAV: \(rel)"
                    )
                    referencedRelPaths.insert(rel)
                }
            }

            if let releaseMap = sounds.release {
                for (_, relPaths) in releaseMap {
                    for rel in relPaths {
                        let fullURL = dirURL.appendingPathComponent(rel).standardizedFileURL
                        XCTAssertTrue(
                            fullURL.path.hasPrefix(dirURL.path + "/"),
                            "Pack \(pack.id) release path escapes pack directory: \(rel)"
                        )
                        XCTAssertTrue(
                            fm.fileExists(atPath: fullURL.path),
                            "Pack \(pack.id) missing release WAV: \(rel)"
                        )
                        referencedRelPaths.insert(rel)
                    }
                }
            }

            XCTAssertFalse(pack.soundURLs(for: .alpha, phase: .press).isEmpty, "Pack \(pack.id) missing alpha press sounds")
            XCTAssertFalse(pack.soundURLs(for: .space, phase: .press).isEmpty, "Pack \(pack.id) missing space press sounds")
            XCTAssertFalse(pack.soundURLs(for: .enter, phase: .press).isEmpty, "Pack \(pack.id) missing enter press sounds")
            XCTAssertFalse(pack.soundURLs(for: .backspace, phase: .press).isEmpty, "Pack \(pack.id) missing backspace press sounds")

            // Check for orphan WAV files on disk.
            let enumerator = fm.enumerator(
                at: dirURL,
                includingPropertiesForKeys: [.isRegularFileKey],
                options: [.skipsHiddenFiles]
            )
            var diskWAVRelPaths = Set<String>()
            while let fileURL = enumerator?.nextObject() as? URL {
                guard fileURL.pathExtension.lowercased() == "wav" else { continue }
                let standardized = fileURL.standardizedFileURL.path
                let prefix = dirURL.path + "/"
                XCTAssertTrue(standardized.hasPrefix(prefix))
                let rel = String(standardized.dropFirst(prefix.count))
                diskWAVRelPaths.insert(rel)
            }

            let orphans = diskWAVRelPaths.subtracting(referencedRelPaths).sorted()
            XCTAssertTrue(orphans.isEmpty, "Pack \(pack.id) has orphan unreferenced WAV files: \(orphans)")
        }
    }

    func testAllBuiltInWAVAudioQualityStandards() throws {
        let packs = SoundPackLoader.shared.loadBuiltInPacks()
        XCTAssertFalse(packs.isEmpty)

        var checkedCount = 0
        for pack in packs {
            let dirURL = try XCTUnwrap(pack.directoryURL)
            let sounds = try XCTUnwrap(pack.sounds)

            var allPaths = Set<String>()
            sounds.press.values.forEach { allPaths.formUnion($0) }
            sounds.release?.values.forEach { allPaths.formUnion($0) }

            for rel in allPaths.sorted() {
                let wavURL = dirURL.appendingPathComponent(rel)
                let wav = try parsePCM16WAV(at: wavURL)
                let label = "\(pack.id)/\(rel)"

                XCTAssertEqual(wav.audioFormat, 1, "\(label) must be uncompressed PCM (format 1)")
                XCTAssertEqual(wav.channels, expectedChannels, "\(label) must be stereo (2ch)")
                XCTAssertEqual(wav.sampleRate, expectedSampleRate, "\(label) must be \(expectedSampleRate) Hz")
                XCTAssertEqual(wav.bitsPerSample, expectedBitsPerSample, "\(label) must be 16-bit")
                XCTAssertGreaterThan(wav.frameCount, 0, "\(label) has zero audio frames")

                var peakAbs: Int32 = 0
                var clippedCount = 0
                for sample in wav.samples {
                    let absVal = abs(Int32(sample))
                    if absVal > peakAbs { peakAbs = absVal }
                    if absVal >= maxClippedThreshold { clippedCount += 1 }
                }

                XCTAssertEqual(clippedCount, 0, "\(label) has \(clippedCount) clipped samples (abs >= \(maxClippedThreshold))")
                XCTAssertGreaterThan(peakAbs, 0, "\(label) is completely silent")

                let peakDbfs = 20.0 * log10(Double(peakAbs) / 32_768.0)
                let isRelease = rel.hasPrefix("release/")
                let minPeakDbfs = isRelease ? -36.0 : -18.0
                let maxPeakDbfs = -0.5
                XCTAssertGreaterThanOrEqual(
                    peakDbfs,
                    minPeakDbfs,
                    "\(label) peak too quiet: \(String(format: "%.2f", peakDbfs)) dBFS"
                )
                XCTAssertLessThanOrEqual(
                    peakDbfs,
                    maxPeakDbfs,
                    "\(label) peak too hot: \(String(format: "%.2f", peakDbfs)) dBFS"
                )

                // Lead silence check: first frame where abs(sample) >= 2% of peak.
                let onsetThreshold = max(16.0, Double(peakAbs) * 0.02)
                var onsetFrame = wav.frameCount
                let chCount = Int(wav.channels)
                for frame in 0..<wav.frameCount {
                    var frameMax: Int32 = 0
                    for ch in 0..<chCount {
                        let v = abs(Int32(wav.samples[frame * chCount + ch]))
                        if v > frameMax { frameMax = v }
                    }
                    if Double(frameMax) >= onsetThreshold {
                        onsetFrame = frame
                        break
                    }
                }
                let leadSilenceMs = (Double(onsetFrame) / Double(wav.sampleRate)) * 1000.0
                XCTAssertLessThan(
                    leadSilenceMs,
                    maxLeadSilenceMs,
                    "\(label) leading silence too long: \(String(format: "%.2f", leadSilenceMs)) ms"
                )

                checkedCount += 1
            }
        }

        XCTAssertGreaterThan(checkedCount, 0, "No WAV files were checked")
    }

    func testSoundPackRejectsPathTraversal() throws {
        let tmpDir = FileManager.default.temporaryDirectory
            .appendingPathComponent("klickr-traversal-test-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: tmpDir, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: tmpDir) }

        let parentSecret = tmpDir.appendingPathComponent("secret.wav")
        try Data([0, 1, 2, 3]).write(to: parentSecret)

        let packDir = tmpDir.appendingPathComponent("evil-pack")
        try FileManager.default.createDirectory(at: packDir, withIntermediateDirectories: true)

        let pack = SoundPack(
            schemaVersion: 2,
            id: "evil-pack",
            name: "Evil Pack",
            type: "Linear",
            description: "Path traversal regression test",
            author: "Test",
            license: "MIT",
            sourceURL: nil,
            keyGroups: ["alpha"],
            sounds: SoundPackManifestSounds(
                press: [
                    "alpha": ["../secret.wav", "/etc/passwd", "press/../../secret.wav"]
                ],
                release: [
                    "alpha": ["../secret.wav"]
                ]
            ),
            directoryURL: packDir,
            isCustom: true
        )

        XCTAssertTrue(pack.soundURLs(for: .alpha, phase: .press).isEmpty)
        XCTAssertTrue(pack.soundURLs(for: .alpha, phase: .release).isEmpty)
    }

    func testSoundPackRejectsSymlinkEscape() throws {
        let fm = FileManager.default
        let tmpDir = fm.temporaryDirectory
            .appendingPathComponent("klickr-symlink-test-\(UUID().uuidString)")
        try fm.createDirectory(at: tmpDir, withIntermediateDirectories: true)
        defer { try? fm.removeItem(at: tmpDir) }

        let outsideFile = tmpDir.appendingPathComponent("outside.wav")
        try Data([0, 1, 2, 3]).write(to: outsideFile)

        let packDir = tmpDir.appendingPathComponent("symlink-pack")
        let pressDir = packDir.appendingPathComponent("press")
        try fm.createDirectory(at: pressDir, withIntermediateDirectories: true)
        let escapingLink = pressDir.appendingPathComponent("escape.wav")
        try fm.createSymbolicLink(at: escapingLink, withDestinationURL: outsideFile)

        let pack = SoundPack(
            schemaVersion: 2,
            id: "symlink-pack",
            name: "Symlink Pack",
            type: "Linear",
            description: "Symlink escape regression test",
            author: "Test",
            license: "MIT",
            sourceURL: nil,
            keyGroups: ["alpha"],
            sounds: SoundPackManifestSounds(
                press: ["alpha": ["press/escape.wav"]],
                release: ["alpha": ["press/escape.wav"]]
            ),
            directoryURL: packDir,
            isCustom: true
        )

        XCTAssertTrue(pack.soundURLs(for: .alpha, phase: .press).isEmpty)
        XCTAssertTrue(pack.soundURLs(for: .alpha, phase: .release).isEmpty)
    }

    private struct ParsedWAV {
        let audioFormat: UInt16
        let channels: UInt16
        let sampleRate: UInt32
        let bitsPerSample: UInt16
        let samples: [Int16]

        var frameCount: Int {
            let ch = Int(channels)
            return ch > 0 ? samples.count / ch : 0
        }
    }

    private func parsePCM16WAV(at url: URL) throws -> ParsedWAV {
        let data = try Data(contentsOf: url)
        guard data.count >= 44 else {
            throw NSError(domain: "WAVParse", code: 1, userInfo: [NSLocalizedDescriptionKey: "File too small: \(url.lastPathComponent)"])
        }

        let riff = String(decoding: data[0..<4], as: UTF8.self)
        let wave = String(decoding: data[8..<12], as: UTF8.self)
        guard riff == "RIFF", wave == "WAVE" else {
            throw NSError(domain: "WAVParse", code: 2, userInfo: [NSLocalizedDescriptionKey: "Not a RIFF/WAVE file: \(url.lastPathComponent)"])
        }

        var offset = 12
        var audioFormat: UInt16 = 0
        var channels: UInt16 = 0
        var sampleRate: UInt32 = 0
        var bitsPerSample: UInt16 = 0
        var pcmBytes: Data?

        while offset + 8 <= data.count {
            let chunkId = String(decoding: data[offset..<(offset + 4)], as: UTF8.self)
            let chunkSize = Int(readUInt32LE(data, at: offset + 4))
            let chunkStart = offset + 8
            let chunkEnd = chunkStart + chunkSize
            guard chunkEnd <= data.count else { break }

            if chunkId == "fmt " && chunkSize >= 16 {
                audioFormat = readUInt16LE(data, at: chunkStart)
                channels = readUInt16LE(data, at: chunkStart + 2)
                sampleRate = readUInt32LE(data, at: chunkStart + 4)
                bitsPerSample = readUInt16LE(data, at: chunkStart + 14)
            } else if chunkId == "data" {
                pcmBytes = data[chunkStart..<chunkEnd]
            }

            offset = chunkEnd + (chunkSize % 2)
        }

        guard let bytes = pcmBytes else {
            throw NSError(domain: "WAVParse", code: 3, userInfo: [NSLocalizedDescriptionKey: "Missing data chunk: \(url.lastPathComponent)"])
        }

        let sampleCount = bytes.count / 2
        var samples = [Int16]()
        samples.reserveCapacity(sampleCount)
        bytes.withUnsafeBytes { raw in
            for idx in 0..<sampleCount {
                let lo = UInt16(raw[idx * 2])
                let hi = UInt16(raw[idx * 2 + 1])
                samples.append(Int16(bitPattern: lo | (hi << 8)))
            }
        }

        return ParsedWAV(
            audioFormat: audioFormat,
            channels: channels,
            sampleRate: sampleRate,
            bitsPerSample: bitsPerSample,
            samples: samples
        )
    }

    private func readUInt16LE(_ data: Data, at offset: Int) -> UInt16 {
        UInt16(data[offset]) | (UInt16(data[offset + 1]) << 8)
    }

    private func readUInt32LE(_ data: Data, at offset: Int) -> UInt32 {
        UInt32(data[offset])
            | (UInt32(data[offset + 1]) << 8)
            | (UInt32(data[offset + 2]) << 16)
            | (UInt32(data[offset + 3]) << 24)
    }
}
