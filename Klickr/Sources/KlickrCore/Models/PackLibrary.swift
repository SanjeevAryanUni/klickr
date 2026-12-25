import Foundation
import AVFoundation
import Combine

public enum PackLibraryError: LocalizedError, Equatable, Sendable {
    case invalidFolder(URL)
    case missingManifest
    case invalidManifest(String)
    case unsupportedSchemaVersion(Int)
    case invalidPackID(String)
    case duplicatePackID(String)
    case builtInPackProtected(String)
    case packNotFound(String)
    case tooManyFiles(count: Int, limit: Int)
    case packTooLarge(bytes: Int64, limitBytes: Int64)
    case symlinkNotAllowed(String)
    case invalidPath(String)
    case missingAudioFiles
    case unreadableAudioFile(String)
    case ioFailure(String)

    public var errorDescription: String? {
        switch self {
        case .invalidFolder(let url):
            return "The selected path is not a readable folder: \(url.lastPathComponent)."
        case .missingManifest:
            return "This folder is missing a required manifest.json file."
        case .invalidManifest(let detail):
            return "The sound pack manifest.json is invalid: \(detail)"
        case .unsupportedSchemaVersion(let version):
            return "Unsupported sound pack schema version \(version). Klickr supports Schema v2 (or legacy folders without schemaVersion)."
        case .invalidPackID(let id):
            return "Invalid pack ID '\(id)'. Use 1–64 letters, numbers, hyphens, or underscores starting with a letter or number."
        case .duplicatePackID(let id):
            return "A sound pack with ID '\(id)' is already installed."
        case .builtInPackProtected(let id):
            return "Built-in sound pack '\(id)' cannot be removed."
        case .packNotFound(let id):
            return "Custom sound pack '\(id)' was not found."
        case .tooManyFiles(let count, let limit):
            return "Sound pack contains \(count) files and folders, exceeding the limit of \(limit)."
        case .packTooLarge(let bytes, let limitBytes):
            let mb = Double(bytes) / (1024 * 1024)
            let limitMB = Double(limitBytes) / (1024 * 1024)
            return String(format: "Sound pack is %.1f MB, exceeding the %.0f MB limit.", mb, limitMB)
        case .symlinkNotAllowed(let name):
            return "Symbolic links are not allowed inside imported sound packs (\(name))."
        case .invalidPath(let path):
            return "Manifest references an invalid or missing audio path: '\(path)'."
        case .missingAudioFiles:
            return "Sound pack does not contain any playable press audio files."
        case .unreadableAudioFile(let path):
            return "Audio file could not be decoded: '\(path)'."
        case .ioFailure(let detail):
            return "Failed to install or remove sound pack: \(detail)"
        }
    }
}

public final class PackLibrary: ObservableObject, @unchecked Sendable {
    public static let shared = PackLibrary()

    public static let maxImportBytes: Int64 = 50 * 1024 * 1024
    public static let maxImportFileCount: Int = 200
    private static let maxManifestBytes: Int64 = 2 * 1024 * 1024
    private static let allowedMetadataFiles: Set<String> = [
        "LICENSE", "LICENSE.txt", "LICENSE.md", "README.md", "CREDITS.md"
    ]

    @Published public private(set) var packs: [SoundPack] = []

    private let lock = NSLock()
    private var cachedPacks: [SoundPack] = []
    private var cachedPacksById: [String: SoundPack] = [:]

    private init() {}

    public var customPacksDirectory: URL {
        let appSupport = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask).first
            ?? FileManager.default.homeDirectoryForCurrentUser.appendingPathComponent("Library/Application Support", isDirectory: true)
        return appSupport
            .appendingPathComponent("Klickr", isDirectory: true)
            .appendingPathComponent("SoundPacks", isDirectory: true)
    }

    public func reload() {
        let builtIn = SoundPackLoader.shared.loadBuiltInPacks()
        let builtInIds = Set(builtIn.map { $0.id.lowercased() })

        var custom: [SoundPack] = []
        let fm = FileManager.default
        let customDir = customPacksDirectory
        var isDir: ObjCBool = false
        if fm.fileExists(atPath: customDir.path, isDirectory: &isDir), isDir.boolValue {
            let loadedCustom = SoundPackLoader.shared.loadPacks(from: customDir, isCustom: true)
            var seenIds = builtInIds
            for pack in loadedCustom {
                guard Self.isValidPackID(pack.id) else { continue }
                let normalizedId = pack.id.lowercased()
                guard !seenIds.contains(normalizedId) else { continue }
                seenIds.insert(normalizedId)
                custom.append(pack)
            }
        }

        let combined = (builtIn + custom).sorted { lhs, rhs in
            let comparison = lhs.name.localizedCaseInsensitiveCompare(rhs.name)
            if comparison != .orderedSame {
                return comparison == .orderedAscending
            }
            return lhs.id < rhs.id
        }

        publishPacks(combined)
    }

    public func pack(withId id: String) -> SoundPack? {
        lock.lock()
        defer { lock.unlock() }
        return cachedPacksById[id]
    }

    public func importCustomPack(from folderURL: URL) throws -> SoundPack {
        let fm = FileManager.default
        var isSourceDir: ObjCBool = false
        guard fm.fileExists(atPath: folderURL.path, isDirectory: &isSourceDir), isSourceDir.boolValue else {
            throw PackLibraryError.invalidFolder(folderURL)
        }

        let sourceRoot = folderURL.resolvingSymlinksInPath().standardizedFileURL

        // 1. Scan directory tree enforcing file count, size, and symlink limits.
        try validateFolderTree(at: sourceRoot)

        // 2. Read & validate manifest.json.
        let manifestURL = sourceRoot.appendingPathComponent("manifest.json")
        guard let manifestValues = try? manifestURL.resourceValues(forKeys: [.isRegularFileKey, .isSymbolicLinkKey, .fileSizeKey]),
              manifestValues.isSymbolicLink != true,
              manifestValues.isRegularFile == true else {
            throw PackLibraryError.missingManifest
        }
        if let size = manifestValues.fileSize, Int64(size) > Self.maxManifestBytes {
            throw PackLibraryError.invalidManifest("manifest.json exceeds 2 MB.")
        }

        let manifestData: Data
        do {
            manifestData = try Data(contentsOf: manifestURL)
        } catch {
            throw PackLibraryError.invalidManifest(error.localizedDescription)
        }

        var pack: SoundPack
        do {
            pack = try JSONDecoder().decode(SoundPack.self, from: manifestData)
        } catch {
            throw PackLibraryError.invalidManifest(error.localizedDescription)
        }

        if let version = pack.schemaVersion, version != 2 {
            throw PackLibraryError.unsupportedSchemaVersion(version)
        }

        let trimmedID = pack.id.trimmingCharacters(in: .whitespacesAndNewlines)
        guard Self.isValidPackID(trimmedID) else {
            throw PackLibraryError.invalidPackID(pack.id)
        }
        let trimmedName = pack.name.trimmingCharacters(in: .whitespacesAndNewlines)
        if trimmedName.isEmpty {
            throw PackLibraryError.invalidManifest("name must not be empty.")
        }
        let trimmedType = pack.type.trimmingCharacters(in: .whitespacesAndNewlines)
        if trimmedType.isEmpty {
            throw PackLibraryError.invalidManifest("type must not be empty.")
        }

        // Check case-insensitive ID collision against installed packs and existing custom folders.
        let existing = currentPacks()
        if existing.contains(where: { $0.id.lowercased() == trimmedID.lowercased() }) {
            throw PackLibraryError.duplicatePackID(trimmedID)
        }

        // Normalize id/name/type if whitespace was trimmed.
        let needsManifestRewrite = (trimmedID != pack.id) || (trimmedName != pack.name) || (trimmedType != pack.type)
        if needsManifestRewrite {
            pack = SoundPack(
                schemaVersion: pack.schemaVersion,
                id: trimmedID,
                name: trimmedName,
                type: trimmedType,
                description: pack.description,
                author: pack.author,
                license: pack.license,
                sourceURL: pack.sourceURL,
                keyGroups: pack.keyGroups,
                sounds: pack.sounds,
                directoryURL: sourceRoot,
                isCustom: true
            )
        } else {
            pack.directoryURL = sourceRoot
            pack.isCustom = true
        }

        // 3. Collect and verify referenced audio files strictly inside sourceRoot.
        let relativeAudioPaths = try collectAndVerifyAudioPaths(for: pack, in: sourceRoot)
        for relPath in relativeAudioPaths {
            guard let audioURL = SoundPack.resolveSafeURL(relativePath: relPath, in: sourceRoot) else {
                throw PackLibraryError.invalidPath(relPath)
            }
            try verifyAudioDecodable(url: audioURL, relativePath: relPath)
        }

        // 4. Stage copy into customPacksDirectory atomically.
        let customRoot = customPacksDirectory
        do {
            try fm.createDirectory(at: customRoot, withIntermediateDirectories: true)
        } catch {
            throw PackLibraryError.ioFailure(error.localizedDescription)
        }

        let resolvedCustomRoot = customRoot.resolvingSymlinksInPath().standardizedFileURL
        let destinationURL = resolvedCustomRoot.appendingPathComponent(pack.id, isDirectory: true).standardizedFileURL
        guard SoundPack.isStrictlyInside(destinationURL, directory: resolvedCustomRoot) else {
            throw PackLibraryError.invalidPackID(pack.id)
        }

        if fm.fileExists(atPath: destinationURL.path) {
            throw PackLibraryError.duplicatePackID(pack.id)
        }

        let stagingURL = resolvedCustomRoot.appendingPathComponent(".importing-\(UUID().uuidString)", isDirectory: true)
        var committed = false
        defer {
            if !committed {
                try? fm.removeItem(at: stagingURL)
            }
        }

        do {
            try fm.createDirectory(at: stagingURL, withIntermediateDirectories: true)

            // Write manifest.json (preserve original if ID unchanged, else re-encode normalized pack).
            let destManifest = stagingURL.appendingPathComponent("manifest.json")
            if needsManifestRewrite {
                let encoder = JSONEncoder()
                encoder.outputFormatting = [.prettyPrinted, .sortedKeys]
                let normalizedData = try encoder.encode(pack)
                try normalizedData.write(to: destManifest, options: .atomic)
            } else {
                try fm.copyItem(at: manifestURL, to: destManifest)
            }

            // Copy optional metadata/license files if regular non-symlink files exist at root.
            for metaName in Self.allowedMetadataFiles {
                if let metaSource = SoundPack.resolveSafeURL(relativePath: metaName, in: sourceRoot) {
                    let metaDest = stagingURL.appendingPathComponent(metaName)
                    if !fm.fileExists(atPath: metaDest.path) {
                        try fm.copyItem(at: metaSource, to: metaDest)
                    }
                }
            }

            // Copy verified audio files preserving relative layout.
            for relPath in relativeAudioPaths {
                guard let sourceFile = SoundPack.resolveSafeURL(relativePath: relPath, in: sourceRoot) else {
                    throw PackLibraryError.invalidPath(relPath)
                }
                let destFile = stagingURL.appendingPathComponent(relPath).standardizedFileURL
                let destParent = destFile.deletingLastPathComponent()
                guard SoundPack.isStrictlyInside(destFile, directory: stagingURL) else {
                    throw PackLibraryError.invalidPath(relPath)
                }
                try fm.createDirectory(at: destParent, withIntermediateDirectories: true)
                if !fm.fileExists(atPath: destFile.path) {
                    try fm.copyItem(at: sourceFile, to: destFile)
                }
            }

            try fm.moveItem(at: stagingURL, to: destinationURL)
            committed = true
        } catch let error as PackLibraryError {
            throw error
        } catch {
            throw PackLibraryError.ioFailure(error.localizedDescription)
        }

        pack.directoryURL = destinationURL
        pack.isCustom = true
        reload()
        return pack
    }

    public func removeCustomPack(id: String) throws {
        guard Self.isValidPackID(id) else {
            throw PackLibraryError.invalidPackID(id)
        }

        if let existing = currentPacks().first(where: { $0.id.lowercased() == id.lowercased() }), !existing.isCustom {
            throw PackLibraryError.builtInPackProtected(existing.id)
        }

        let fm = FileManager.default
        let customRoot = customPacksDirectory
        var isRootDir: ObjCBool = false
        guard fm.fileExists(atPath: customRoot.path, isDirectory: &isRootDir), isRootDir.boolValue else {
            throw PackLibraryError.packNotFound(id)
        }

        let resolvedRoot = customRoot.resolvingSymlinksInPath().standardizedFileURL
        let targetURL = resolvedRoot.appendingPathComponent(id, isDirectory: true).standardizedFileURL
        guard SoundPack.isStrictlyInside(targetURL, directory: resolvedRoot) else {
            throw PackLibraryError.invalidPackID(id)
        }

        guard let values = try? targetURL.resourceValues(forKeys: [.isDirectoryKey, .isSymbolicLinkKey]),
              values.isSymbolicLink != true,
              values.isDirectory == true else {
            throw PackLibraryError.packNotFound(id)
        }

        do {
            try fm.removeItem(at: targetURL)
        } catch {
            throw PackLibraryError.ioFailure(error.localizedDescription)
        }

        reload()
    }

    // MARK: - Validation Helpers

    public static func isValidPackID(_ id: String) -> Bool {
        guard !id.isEmpty, id.count <= 64 else { return false }
        var iterator = id.unicodeScalars.makeIterator()
        guard let first = iterator.next(), isASCIIAlphanumeric(first) else {
            return false
        }
        while let scalar = iterator.next() {
            if !isASCIIAlphanumeric(scalar) && scalar != "-" && scalar != "_" {
                return false
            }
        }
        return true
    }

    private static func isASCIIAlphanumeric(_ scalar: Unicode.Scalar) -> Bool {
        (scalar.value >= 0x30 && scalar.value <= 0x39) || // 0-9
        (scalar.value >= 0x41 && scalar.value <= 0x5A) || // A-Z
        (scalar.value >= 0x61 && scalar.value <= 0x7A)    // a-z
    }

    private func validateFolderTree(at root: URL) throws {
        let fm = FileManager.default
        let resourceKeys: Set<URLResourceKey> = [
            .isRegularFileKey,
            .isDirectoryKey,
            .isSymbolicLinkKey,
            .fileSizeKey
        ]

        guard let enumerator = fm.enumerator(
            at: root,
            includingPropertiesForKeys: Array(resourceKeys),
            options: []
        ) else {
            throw PackLibraryError.invalidFolder(root)
        }

        var entryCount = 0
        var totalBytes: Int64 = 0

        for case let entryURL as URL in enumerator {
            let values: URLResourceValues
            do {
                values = try entryURL.resourceValues(forKeys: resourceKeys)
            } catch {
                throw PackLibraryError.ioFailure(error.localizedDescription)
            }

            if values.isSymbolicLink == true {
                throw PackLibraryError.symlinkNotAllowed(entryURL.lastPathComponent)
            }

            guard values.isRegularFile == true || values.isDirectory == true else {
                throw PackLibraryError.invalidPath(entryURL.lastPathComponent)
            }

            guard SoundPack.isStrictlyInside(entryURL, directory: root) else {
                throw PackLibraryError.invalidPath(entryURL.lastPathComponent)
            }

            // Count both directories and regular files to prevent empty-directory DoS.
            entryCount += 1
            if entryCount > Self.maxImportFileCount {
                throw PackLibraryError.tooManyFiles(count: entryCount, limit: Self.maxImportFileCount)
            }

            if values.isRegularFile == true {
                let size = Int64(values.fileSize ?? 0)
                totalBytes += size
                if totalBytes > Self.maxImportBytes {
                    throw PackLibraryError.packTooLarge(bytes: totalBytes, limitBytes: Self.maxImportBytes)
                }
            }
        }
    }

    private func collectAndVerifyAudioPaths(for pack: SoundPack, in root: URL) throws -> [String] {
        var uniquePaths: [String] = []
        var seen = Set<String>()

        func appendPath(_ relPath: String) {
            if seen.insert(relPath).inserted {
                uniquePaths.append(relPath)
            }
        }

        if let sounds = pack.sounds {
            var hasPressAudio = false
            for paths in sounds.press.values {
                for relPath in paths {
                    guard SoundPack.resolveSafeURL(relativePath: relPath, in: root) != nil else {
                        throw PackLibraryError.invalidPath(relPath)
                    }
                    hasPressAudio = true
                    appendPath(relPath)
                }
            }
            if !hasPressAudio {
                throw PackLibraryError.missingAudioFiles
            }

            if let releaseMap = sounds.release {
                for paths in releaseMap.values {
                    for relPath in paths {
                        guard SoundPack.resolveSafeURL(relativePath: relPath, in: root) != nil else {
                            throw PackLibraryError.invalidPath(relPath)
                        }
                        appendPath(relPath)
                    }
                }
            }
            return uniquePaths
        }

        // Legacy folder fallback (no `sounds` map in manifest.json).
        let baseResolved = root.resolvingSymlinksInPath().standardizedFileURL
        let basePrefix = baseResolved.path.hasSuffix("/") ? baseResolved.path : baseResolved.path + "/"
        var hasPressAudio = false

        for group in KeyGroup.allCases {
            for url in pack.soundURLs(for: group, phase: .press) {
                if url.path.hasPrefix(basePrefix) {
                    let rel = String(url.path.dropFirst(basePrefix.count))
                    hasPressAudio = true
                    appendPath(rel)
                }
            }
            for url in pack.soundURLs(for: group, phase: .release) {
                if url.path.hasPrefix(basePrefix) {
                    let rel = String(url.path.dropFirst(basePrefix.count))
                    appendPath(rel)
                }
            }
        }

        guard hasPressAudio else {
            throw PackLibraryError.missingAudioFiles
        }
        return uniquePaths
    }

    private func verifyAudioDecodable(url: URL, relativePath: String) throws {
        do {
            let file = try AVAudioFile(forReading: url)
            guard file.length > 0,
                  file.processingFormat.sampleRate > 0,
                  file.processingFormat.channelCount > 0 else {
                throw PackLibraryError.unreadableAudioFile(relativePath)
            }
        } catch let error as PackLibraryError {
            throw error
        } catch {
            throw PackLibraryError.unreadableAudioFile(relativePath)
        }
    }

    private func currentPacks() -> [SoundPack] {
        lock.lock()
        defer { lock.unlock() }
        return cachedPacks
    }

    private func publishPacks(_ newPacks: [SoundPack]) {
        lock.lock()
        cachedPacks = newPacks
        cachedPacksById = Dictionary(newPacks.map { ($0.id, $0) }, uniquingKeysWith: { first, _ in first })
        lock.unlock()

        if Thread.isMainThread {
            self.packs = newPacks
        } else {
            DispatchQueue.main.async { [weak self] in
                self?.packs = newPacks
            }
        }
    }
}
