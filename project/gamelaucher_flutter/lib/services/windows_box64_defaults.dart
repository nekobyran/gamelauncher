import 'dart:convert';
import 'dart:io';
import 'dart:typed_data';

/// Keep Box64 translation enabled for x64 Go executables with full flag
/// preservation. Larger blocks and direct call/return linkage trade extra
/// translation work for throughput; StrongMem barriers are omitted in this
/// aggressive profile while Box64 atomics remain locked.
String windowsBox64Defaults(File executable, {required bool virgl}) {
  final stream = executable.openSync();
  try {
    final header = stream.readSync(64);
    if (header.length < 64 || header[0] != 77 || header[1] != 90) return '';
    final pe = ByteData.sublistView(header).getUint32(60, Endian.little);
    if (pe + 6 > stream.lengthSync()) return '';
    stream.setPositionSync(pe);
    final signature = ByteData.sublistView(stream.readSync(6));
    if (signature.getUint32(0, Endian.little) != 0x4550 ||
        signature.getUint16(4, Endian.little) != 0x8664) {
      return '';
    }
    stream.setPositionSync(0);
    var carry = '';
    var go = false;
    var openGl = false;
    final glImport = RegExp(r'opengl32\.dll', caseSensitive: false);
    while (true) {
      final bytes = stream.readSync(1024 * 1024);
      if (bytes.isEmpty) break;
      final chunk = carry + latin1.decode(bytes);
      go = go || chunk.contains('\xff Go buildinf:') || chunk.contains('Go build ID:');
      openGl = openGl || (virgl && glImport.hasMatch(chunk));
      if (go && (!virgl || openGl)) break;
      carry = chunk.length > 16 ? chunk.substring(chunk.length - 16) : chunk;
    }
    if (!go) return '';
    return [
      'BOX64_DYNAREC_NATIVEFLAGS=0 BOX64_DYNAREC_SAFEFLAGS=2',
      'BOX64_DYNAREC_BIGBLOCK=3 BOX64_DYNAREC_CALLRET=1',
      'BOX64_DYNAREC_STRONGMEM=0 BOX64_DYNAREC_DF=1 BOX64_DYNAREC_PAUSE=0',
      'GOMAXPROCS=4 GODEBUG=asyncpreemptoff=1 BOX64_AVX=0 BOX64_MMAP32=1',
      if (openGl) 'MESA_GL_VERSION_OVERRIDE=3.3 MESA_GLSL_VERSION_OVERRIDE=330',
    ].join(' ');
  } finally {
    stream.closeSync();
  }
}
