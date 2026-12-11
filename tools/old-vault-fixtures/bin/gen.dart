// Fixture generator for the new Folio's importer of old (Flutter) vaults.
//
// Uses the OLD APP'S OWN CODE, copied verbatim from FolioApp/lib (never edited):
//   crypto/vault_crypto.dart        -> VaultCrypto.wrapDek / encryptPayload (Argon2id + AES-256-GCM)
//   data/vault_payload.dart         -> VaultPayload.encodeUtf8 (the vault.bin JSON)
//   git/vault_payload_converters.dart -> VaultPayloadToTree.decompose (the repo/ tree, format v1)
// The few file writes that live in classes needing Flutter plugins (VaultRepository.createVault,
// VaultMigrationTool.migrateVault) are mirrored line by line, with references below.
// All content is invented.
import 'dart:convert';
import 'dart:io';
import 'dart:typed_data';

import 'package:folio/crypto/vault_crypto.dart';
import 'package:folio/data/vault_payload.dart';
import 'package:folio/git/vault_payload_converters.dart';
import 'package:folio/models/block.dart';
import 'package:folio/models/folio_page.dart';
import 'package:path/path.dart' as p;

const pw = 'Contraseña de prueba ñandú 🦜 42';

FolioPage page(String id, String title,
    {String? parent, String? emoji, List<FolioBlock>? blocks, DateTime? trashed}) {
  return FolioPage(
      id: id, title: title, parentId: parent, emoji: emoji, blocks: blocks, trashedAt: trashed);
}

FolioBlock b(String id, String type, String text, {bool? checked, int depth = 0, String? url}) =>
    FolioBlock(id: id, type: type, text: text, checked: checked, depth: depth, url: url);

VaultPayload smallPayload(String tag, {bool attachments = false}) {
  final pages = <FolioPage>[
    page('${tag}p1', 'Diario de viaje — Málaga', emoji: '🌊', blocks: [
      b('${tag}b1', 'h1', 'Día 1: llegada'),
      b('${tag}b2', 'paragraph', 'Comimos **espetos** y _boquerones_ junto al mar. Café ☕ y churros.'),
      b('${tag}b3', 'todo', 'Comprar crema solar', checked: true),
      b('${tag}b4', 'todo', 'Visitar la Alcazaba', checked: false),
      b('${tag}b5', 'bullet', 'Nivel anidado', depth: 1),
      b('${tag}b6', 'code', 'fn main() { println!("¡hola!"); }'),
      if (attachments) b('${tag}b7', 'image', '', url: 'attachments/foto-playa.png'),
      if (attachments) b('${tag}b8', 'file', 'billete.pdf', url: 'attachments/billete.pdf'),
    ]),
    page('${tag}p2', 'Recetas', blocks: [b('${tag}b9', 'paragraph', 'Gazpacho: tomate, pepino, pimiento, ajo.')]),
    page('${tag}p3', 'Subpágina de recetas — ñoquis', parent: '${tag}p2',
        blocks: [b('${tag}b10', 'numbered', 'Hervir agua con sal'), b('${tag}b11', 'numbered', 'Añadir los ñoquis')]),
    page('${tag}p4', '日本語のページ', blocks: [b('${tag}b12', 'quote', '七転び八起き')]),
    page('${tag}p5', 'Página en la papelera',
        trashed: DateTime.utc(2026, 3, 1, 12), blocks: [b('${tag}b13', 'paragraph', 'Texto borrado')]),
    page('${tag}p6', 'Página vacía'),
  ];
  return VaultPayload(
    pages: pages,
    displayName: 'Libreta $tag',
    pageOrderByParent: {
      '': ['${tag}p4', '${tag}p1', '${tag}p2', '${tag}p6', '${tag}p5'],
      '${tag}p2': ['${tag}p3'],
    },
  );
}

VaultPayload largePayload(int nPages, int nBlocks) {
  final pages = <FolioPage>[];
  for (var i = 0; i < nPages; i++) {
    final blocks = <FolioBlock>[];
    for (var j = 0; j < nBlocks; j++) {
      blocks.add(b('L${i}_$j', j % 10 == 0 ? 'h2' : 'paragraph',
          'Página $i, bloque $j: texto inventado con acentos (áéíóú), eñes y algo de relleno para que pese.'));
    }
    pages.add(page('L$i', 'Página grande $i', parent: i > 0 && i % 10 != 0 ? 'L${i - i % 10}' : null, blocks: blocks));
  }
  return VaultPayload(pages: pages, displayName: 'Libreta grande');
}

Future<void> writeFile(String path, List<int> bytes) async {
  await File(path).parent.create(recursive: true);
  await File(path).writeAsBytes(bytes, flush: true);
}

/// Mirror of VaultRepository.createVault (lib/data/vault_repository.dart:56-79):
/// encrypted: vault.keys = wrapDek(dek, password, version), vault.bin = encryptPayload(json, dek),
/// vault.mode = "encrypted"; plain: vault.bin = json, vault.mode = "plain".
/// [kdf] -1 = the pre-versioning blob (no version byte, legacy Argon2id parameters).
Future<Uint8List?> createV0(String dir, VaultPayload payload, {required bool encrypted, int kdf = 2}) async {
  if (!encrypted) {
    await writeFile(p.join(dir, 'vault.bin'), payload.encodeUtf8());
    await writeFile(p.join(dir, 'vault.mode'), 'plain'.codeUnits);
    return null;
  }
  final dekBytes = VaultCrypto.randomBytes(VaultCrypto.dekLength);
  var wrapped = await VaultCrypto.wrapDek(dek: dekBytes, password: pw, version: kdf < 0 ? 0 : kdf);
  if (kdf < 0) {
    // wrapDek always prefixes the version byte; blobs written before versioning had none
    // (VaultCrypto._legacyWrapLength = 16+12+32+16). Version 0 selects _argon2Legacy.
    wrapped = Uint8List.fromList(wrapped.sublist(1));
  }
  final dek = await VaultCrypto.dekFromBytes(dekBytes);
  final enc = await VaultCrypto.encryptPayload(plain: payload.encodeUtf8(), dek: dek);
  await writeFile(p.join(dir, 'vault.keys'), wrapped);
  await writeFile(p.join(dir, 'vault.bin'), enc);
  await writeFile(p.join(dir, 'vault.mode'), 'encrypted'.codeUnits);

  // Self-check with the old code: right password opens, wrong one fails.
  final back = await VaultCrypto.unwrapDek(wrapped: wrapped, password: pw);
  if (!_eq(back, dekBytes)) throw StateError('unwrap mismatch');
  var wrongFailed = false;
  try {
    await VaultCrypto.unwrapDek(wrapped: wrapped, password: '${pw}x');
  } on VaultCryptoException {
    wrongFailed = true;
  }
  if (!wrongFailed) throw StateError('wrong password accepted');
  final clear = await VaultCrypto.decryptPayload(blob: enc, dek: dek);
  if (VaultPayload.decodeUtf8(clear).pages.length != payload.pages.length) throw StateError('payload mismatch');
  return dekBytes;
}

/// Mirror of VaultMigrationTool.migrateVault (lib/git/vault_migration_tool.dart:83-155) as the
/// session runs it on unlock (_ensureV1AndLoad): vault.bin(.pre-migration) kept, the tree written
/// by the real VaultPayloadToTree.decompose, then vault.format = "1" and vault.v1-verified.
Future<void> migrateToV1(String dir, VaultPayload payload) async {
  final bin = File(p.join(dir, 'vault.bin'));
  if (bin.existsSync()) await bin.copy(p.join(dir, 'vault.bin.pre-migration'));
  final keys = File(p.join(dir, 'vault.keys'));
  if (keys.existsSync()) await keys.copy(p.join(dir, 'vault.keys.pre-migration'));
  final repo = Directory(p.join(dir, 'repo'));
  await VaultPayloadToTree.decompose(payload, repo);
  await File(p.join(dir, 'vault.format')).writeAsString('1', flush: true);
  await File(p.join(dir, 'vault.v1-verified')).writeAsString(
      canonicalJson({'fingerprint': 'fixture', 'verifiedAtMs': 0}),
      flush: true);
}

Future<void> addAttachments(String dir) async {
  // A 1x1 PNG and a small fake PDF; plain files, as VaultStorage io writes them.
  await writeFile(p.join(dir, 'attachments', 'foto-playa.png'), base64Decode(
      'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg=='));
  await writeFile(p.join(dir, 'attachments', 'billete.pdf'), utf8.encode('%PDF-1.4\n% billete inventado ñ\n%%EOF\n'));
}

bool _eq(List<int> a, List<int> b) {
  if (a.length != b.length) return false;
  for (var i = 0; i < a.length; i++) {
    if (a[i] != b[i]) return false;
  }
  return true;
}

Future<void> main(List<String> args) async {
  final out = args[0];
  final large = args.length > 1 ? int.parse(args[1]) : 0;
  final vaults = p.join(out, 'folio_vaults');
  final registry = <Map<String, Object?>>[];
  final sw = Stopwatch()..start();
  Future<void> v(String id, String name, Future<void> Function(String dir) make) async {
    final dir = p.join(vaults, id);
    await make(dir);
    registry.add({'id': id, 'displayName': name, 'createdAtMs': 1767225600000});
    stdout.writeln('$id done at ${sw.elapsedMilliseconds} ms');
  }

  if (large > 0) {
    await v('v0-large', 'Libreta grande', (d) => createV0(d, largePayload(large, 50), encrypted: true, kdf: 2));
  } else {
    await v('v0-legacy', 'Antigua sin versión', (d) => createV0(d, smallPayload('a'), encrypted: true, kdf: -1));
    await v('v0-balanced', 'Equilibrada', (d) => createV0(d, smallPayload('b'), encrypted: true, kdf: 1));
    await v('v0-hardened', 'Reforzada', (d) async {
      await createV0(d, smallPayload('c', attachments: true), encrypted: true, kdf: 2);
      await addAttachments(d);
    });
    await v('v1-hardened', 'Migrada al árbol', (d) async {
      final pl = smallPayload('d', attachments: true);
      await createV0(d, pl, encrypted: true, kdf: 2);
      await addAttachments(d);
      await migrateToV1(d, pl);
    });
    await v('v1-balanced', 'Migrada equilibrada', (d) async {
      final pl = smallPayload('e');
      await createV0(d, pl, encrypted: true, kdf: 1);
      await migrateToV1(d, pl);
    });
    await v('v0-plain', 'Sin cifrar antigua', (d) => createV0(d, smallPayload('f'), encrypted: false));
  }
  // shared_preferences_windows/linux keep one JSON file next to the vaults; keys get "flutter.".
  await writeFile(p.join(out, 'shared_preferences.json'),
      utf8.encode(jsonEncode({'flutter.folio_vault_registry_v1': jsonEncode(registry)})));
  stdout.writeln('all done in ${sw.elapsedMilliseconds} ms');
}
