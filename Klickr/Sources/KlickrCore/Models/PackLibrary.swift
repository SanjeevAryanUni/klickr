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

public struct PackDeletionRollback: Identifiable, Equatable, Sendable {
    public let id: String
    public let pack: SoundPack
    public let rollbackURL: URL
    public let wasSelected: Bool
    public let createdAt: Date

    public init(
        id: String = UUID().uuidString,
        pack: SoundPack,
        rollbackURL: URL,
        wasSelected: Bool,
        createdAt: Date = Date()
    ) {
        self.id = id
        self.pack = pack
        self.rollbackURL = rollbackURL
        self.wasSelected = wasSelected
        self.createdAt = createdAt
    }
}

public final class PackLibrary: ObservableObject, @unchecked Sendable {
    public static let shared = PackLibrary()

    public static let maxImportBytes: Int64 = 50 * 1024 * 1024
    public static let maxImportFileCount: Int = 200
    public static let minSupportedSampleRate: Double = 8_000
    public static let maxSupportedSampleRate: Double = 192_000
    public static let maxSupportedChannels: AVAudioChannelCount = 8
    public static let maxSupportedAudioDurationSeconds: Double = 15.0
    public static let maxSupportedAudioFrames: AVAudioFramePosition = 2_880_000
    static let stagingPrefix = ".importing-"
    private static let maxManifestBytes: Int64 = 2 * 1024 * 1024
    private static let allowedMetadataFiles: Set<String> = [
        "LICENSE", "LICENSE.txt", "LICENSE.md", "README.md", "CREDITS.md"
    ]

    @Published public private(set) var packs: [SoundPack] = []
    @Published public private(set) var pendingRollback: PackDeletionRollback? = nil

    private let customPacksDirectoryOverride: URL?
    private let rollbackDirectoryOverride: URL?
    private let lock = NSLock()
    private var cachedPacks: [SoundPack] = []
    private var cachedPacksById: [String: SoundPack] = [:]
    private var activeStagingNames: Set<String> = []
    private var currentPendingRollback: PackDeletionRollback?
    private var pendingCommitWorkItem: DispatchWorkItem?

    public init(customPacksDirectoryOverride: URL? = nil, rollbackDirectoryOverride: URL? = nil) {
        self.customPacksDirectoryOverride = customPacksDirectoryOverride
        self.rollbackDirectoryOverride = rollbackDirectoryOverride
    }

    public var customPacksDirectory: URL {
        if let customPacksDirectoryOverride {
            return customPacksDirectoryOverride
        }
        let appSupport = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask).first
            ?? FileManager.default.homeDirectoryForCurrentUser.appendingPathComponent("Library/Application Support", isDirectory: true)
        return appSupport
            .appendingPathComponent("Klickr", isDirectory: true)
            .appendingPathComponent("SoundPacks", isDirectory: true)
    }

    private var rollbackRootDirectory: URL {
        rollbackDirectoryOverride ?? FileManager.default.temporaryDirectory
    }

    public func reload() {
        let builtIn = SoundPackLoader.shared.loadBuiltInPacks()
        let builtInIds = Set(builtIn.map { $0.id.lowercased() })

        var custom: [SoundPack] = []
        let fm = FileManager.default
        let customDir = customPacksDirectory
        var isDir: ObjCBool = false
        if fm.fileExists(atPath: customDir.path, isDirectory: &isDir), isDir.boolValue {
            cleanupOrphanedStagingDirectories(in: customDir)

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

    /// Removes orphaned `.importing-*` staging folders left by interrupted imports while
    /// preserving any valid pack directories and active in-progress staging directories.
    public func cleanupOrphanedStagingDirectories(in directory: URL) {
        let fm = FileManager.default
        let resolvedDir = directory.resolvingSymlinksInPath().standardizedFileURL
        var isDir: ObjCBool = false
        guard fm.fileExists(atPath: resolvedDir.path, isDirectory: &isDir), isDir.boolValue else {
            return
        }
        guard let entries = try? fm.contentsOfDirectory(
            at: resolvedDir,
            includingPropertiesForKeys: [.isDirectoryKey, .isSymbolicLinkKey],
            options: []
        ) else {
            return
        }

        lock.lock()
        let activeNames = activeStagingNames
        lock.unlock()

        for entryURL in entries {
            let name = entryURL.lastPathComponent
            guard name.hasPrefix(Self.stagingPrefix), !activeNames.contains(name) else {
                continue
            }
            guard let values = try? entryURL.resourceValues(forKeys: [.isDirectoryKey, .isSymbolicLinkKey]),
                  values.isSymbolicLink != true,
                  values.isDirectory == true,
                  SoundPack.isStrictlyInside(entryURL, directory: resolvedDir) else {
                continue
            }
            try? fm.removeItem(at: entryURL)
        }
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
        if Int64(manifestData.count) > Self.maxManifestBytes {
            throw PackLibraryError.invalidManifest("manifest.json exceeds 2 MB.")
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

        let stagingName = "\(Self.stagingPrefix)\(UUID().uuidString)"
        let stagingURL = resolvedCustomRoot.appendingPathComponent(stagingName, isDirectory: true)
        lock.lock()
        activeStagingNames.insert(stagingName)
        lock.unlock()

        var committed = false
        defer {
            if !committed {
                try? fm.removeItem(at: stagingURL)
            }
            lock.lock()
            activeStagingNames.remove(stagingName)
            lock.unlock()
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

        // If an undo buffer held an older copy of the same ID, retire it cleanly now that the new one landed.
        var obsoleteRollback: PackDeletionRollback?
        lock.lock()
        if let pending = currentPendingRollback, pending.pack.id.lowercased() == pack.id.lowercased() {
            obsoleteRollback = pending
            currentPendingRollback = nil
            pendingCommitWorkItem?.cancel()
            pendingCommitWorkItem = nil
        }
        lock.unlock()
        if let obsoleteRollback {
            commitRemovedCustomPack(obsoleteRollback)
            publishPendingRollback(nil)
        }

        pack.directoryURL = destinationURL
        pack.isCustom = true
        reload()
        return pack
    }

    public func removeCustomPack(id: String) throws {
        let targetURL = try validatedCustomPackURL(for: id)
        do {
            try FileManager.default.removeItem(at: targetURL)
        } catch {
            throw PackLibraryError.ioFailure(error.localizedDescription)
        }
        reload()
    }

    /// Moves a custom pack into an isolated temporary rollback directory so it can be restored within an Undo window.
    public func stageCustomPackRemoval(id: String, wasSelected: Bool = false) throws -> PackDeletionRollback {
        let targetURL = try validatedCustomPackURL(for: id)
        let packInfo = currentPacks().first(where: { $0.id.lowercased() == id.lowercased() }) ?? SoundPack(
            schemaVersion: 2,
            id: id,
            name: id,
            type: "Custom",
            description: "",
            author: "",
            keyGroups: [],
            directoryURL: targetURL,
            isCustom: true
        )

        let fm = FileManager.default
        let rollbackContainer = rollbackRootDirectory
            .appendingPathComponent("klickr-pack-undo-\(UUID().uuidString)", isDirectory: true)
        let rollbackURL = rollbackContainer.appendingPathComponent(packInfo.id, isDirectory: true)

        do {
            try fm.createDirectory(at: rollbackContainer, withIntermediateDirectories: true)
            try fm.moveItem(at: targetURL, to: rollbackURL)
        } catch {
            try? fm.removeItem(at: rollbackContainer)
            throw PackLibraryError.ioFailure(error.localizedDescription)
        }

        reload()
        return PackDeletionRollback(
            pack: packInfo,
            rollbackURL: rollbackURL,
            wasSelected: wasSelected
        )
    }

    /// Moves a previously staged custom pack back from its temporary rollback directory into `customPacksDirectory`.
    @discardableResult
    public func restoreRemovedCustomPack(_ rollback: PackDeletionRollback) throws -> SoundPack {
        let fm = FileManager.default
        guard Self.isValidPackID(rollback.pack.id) else {
            throw PackLibraryError.invalidPackID(rollback.pack.id)
        }
        var isRollbackDir: ObjCBool = false
        guard fm.fileExists(atPath: rollback.rollbackURL.path, isDirectory: &isRollbackDir), isRollbackDir.boolValue else {
            throw PackLibraryError.packNotFound(rollback.pack.id)
        }

        let customRoot = customPacksDirectory
        do {
            try fm.createDirectory(at: customRoot, withIntermediateDirectories: true)
        } catch {
            throw PackLibraryError.ioFailure(error.localizedDescription)
        }

        let resolvedRoot = customRoot.resolvingSymlinksInPath().standardizedFileURL
        let destinationURL = resolvedRoot.appendingPathComponent(rollback.pack.id, isDirectory: true).standardizedFileURL
        guard SoundPack.isStrictlyInside(destinationURL, directory: resolvedRoot) else {
            throw PackLibraryError.invalidPackID(rollback.pack.id)
        }
        if fm.fileExists(atPath: destinationURL.path) {
            throw PackLibraryError.duplicatePackID(rollback.pack.id)
        }

        do {
            try fm.moveItem(at: rollback.rollbackURL, to: destinationURL)
        } catch {
            throw PackLibraryError.ioFailure(error.localizedDescription)
        }

        try? fm.removeItem(at: rollback.rollbackURL.deletingLastPathComponent())
        reload()
        return pack(withId: rollback.pack.id) ?? {
            var restored = rollback.pack
            restored.directoryURL = destinationURL
            restored.isCustom = true
            return restored
        }()
    }

    public func commitRemovedCustomPack(_ rollback: PackDeletionRollback) {
        let containerURL = rollback.rollbackURL.deletingLastPathComponent()
        try? FileManager.default.removeItem(at: containerURL)
    }

    @discardableResult
    public func beginTimedRemoval(
        id: String,
        wasSelected: Bool = false,
        undoWindow: TimeInterval = 5.0
    ) throws -> PackDeletionRollback {
        let rollback = try stageCustomPackRemoval(id: id, wasSelected: wasSelected)
        let workItem = DispatchWorkItem { [weak self] in
            self?.commitPendingRemovalIfMatching(id: rollback.id)
        }

        lock.lock()
        let previousRollback = currentPendingRollback
        let previousWorkItem = pendingCommitWorkItem
        currentPendingRollback = rollback
        pendingCommitWorkItem = workItem
        lock.unlock()

        previousWorkItem?.cancel()
        if let previousRollback {
            commitRemovedCustomPack(previousRollback)
        }

        publishPendingRollback(rollback)
        DispatchQueue.main.asyncAfter(deadline: .now() + max(0.05, undoWindow), execute: workItem)
        return rollback
    }

    @discardableResult
    public func undoPendingRemoval() throws -> (pack: SoundPack, wasSelected: Bool)? {
        lock.lock()
        guard let rollback = currentPendingRollback else {
            lock.unlock()
            return nil
        }
        currentPendingRollback = nil
        pendingCommitWorkItem?.cancel()
        pendingCommitWorkItem = nil
        lock.unlock()

        publishPendingRollback(nil)

        do {
            let restored = try restoreRemovedCustomPack(rollback)
            return (restored, rollback.wasSelected)
        } catch {
            commitRemovedCustomPack(rollback)
            throw error
        }
    }

    public func commitPendingRemoval() {
        lock.lock()
        let rollback = currentPendingRollback
        currentPendingRollback = nil
        pendingCommitWorkItem?.cancel()
        pendingCommitWorkItem = nil
        lock.unlock()

        if let rollback {
            commitRemovedCustomPack(rollback)
        }
        publishPendingRollback(nil)
    }

    private func commitPendingRemovalIfMatching(id: String) {
        lock.lock()
        guard let rollback = currentPendingRollback, rollback.id == id else {
            lock.unlock()
            return
        }
        currentPendingRollback = nil
        pendingCommitWorkItem = nil
        lock.unlock()

        commitRemovedCustomPack(rollback)
        publishPendingRollback(nil)
    }

    private func validatedCustomPackURL(for id: String) throws -> URL {
        guard Self.isValidPackID(id) else {
            throw PackLibraryError.invalidPackID(id)
        }

        let existing = currentPacks().first(where: { $0.id.lowercased() == id.lowercased() })
        if let existing, !existing.isCustom {
            throw PackLibraryError.builtInPackProtected(existing.id)
        }

        let fm = FileManager.default
        let customRoot = customPacksDirectory
        var isRootDir: ObjCBool = false
        guard fm.fileExists(atPath: customRoot.path, isDirectory: &isRootDir), isRootDir.boolValue else {
            throw PackLibraryError.packNotFound(id)
        }

        let resolvedRoot = customRoot.resolvingSymlinksInPath().standardizedFileURL

        if let loadedURL = existing?.directoryURL?.standardizedFileURL,
           SoundPack.isStrictlyInside(loadedURL, directory: resolvedRoot),
           let values = try? loadedURL.resourceValues(forKeys: [.isDirectoryKey, .isSymbolicLinkKey]),
           values.isSymbolicLink != true,
           values.isDirectory == true {
            return loadedURL
        }

        let targetURL = resolvedRoot.appendingPathComponent(id, isDirectory: true).standardizedFileURL
        guard SoundPack.isStrictlyInside(targetURL, directory: resolvedRoot) else {
            throw PackLibraryError.invalidPackID(id)
        }

        guard let values = try? targetURL.resourceValues(forKeys: [.isDirectoryKey, .isSymbolicLinkKey]),
              values.isSymbolicLink != true,
              values.isDirectory == true else {
            throw PackLibraryError.packNotFound(id)
        }

        return targetURL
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

    public static func isValidAudioMetadata(
        sampleRate: Double,
        channelCount: AVAudioChannelCount,
        frameLength: AVAudioFramePosition
    ) -> Bool {
        guard sampleRate.isFinite,
              sampleRate >= minSupportedSampleRate,
              sampleRate <= maxSupportedSampleRate,
              channelCount >= 1,
              channelCount <= maxSupportedChannels,
              frameLength > 0,
              frameLength <= maxSupportedAudioFrames else {
            return false
        }
        let durationSeconds = Double(frameLength) / sampleRate
        return durationSeconds.isFinite && durationSeconds <= maxSupportedAudioDurationSeconds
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
            // Align with Windows/Linux pack validation: verify every path is safe and
            // require at least one playable audio entry under a known KeyGroup press key.
            var hasPressAudio = false
            for (groupKey, paths) in sounds.press {
                let isKnownGroup = KeyGroup(rawValue: groupKey) != nil
                for relPath in paths {
                    guard SoundPack.resolveSafeURL(relativePath: relPath, in: root) != nil else {
                        throw PackLibraryError.invalidPath(relPath)
                    }
                    if isKnownGroup {
                        hasPressAudio = true
                    }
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
            let format = file.processingFormat
            guard Self.isValidAudioMetadata(
                sampleRate: format.sampleRate,
                channelCount: format.channelCount,
                frameLength: file.length
            ) else {
                throw PackLibraryError.unreadableAudioFile(relativePath)
            }

            let probeFrames = AVAudioFrameCount(min(file.length, 4096))
            guard let probeBuffer = AVAudioPCMBuffer(pcmFormat: format, frameCapacity: probeFrames) else {
                throw PackLibraryError.unreadableAudioFile(relativePath)
            }
            try file.read(into: probeBuffer, frameCount: probeFrames)
            guard probeBuffer.frameLength > 0 else {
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

    private func publishPendingRollback(_ rollback: PackDeletionRollback?) {
        if Thread.isMainThread {
            self.pendingRollback = rollback
        } else {
            DispatchQueue.main.async { [weak self] in
                self?.pendingRollback = rollback
            }
        }
    }
}
