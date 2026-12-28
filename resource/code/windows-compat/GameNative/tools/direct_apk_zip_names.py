from collections.abc import Collection
import pathlib
import struct


_UTF8_FLAG = 0x0800
_LOCAL_FILE_HEADER = b"PK\x03\x04"
_CENTRAL_DIRECTORY_HEADER = b"PK\x01\x02"
_END_OF_CENTRAL_DIRECTORY = b"PK\x05\x06"
_END_OF_CENTRAL_DIRECTORY_SIZE = 22
_MAX_ZIP_COMMENT_BYTES = 65535


def canonicalize_against_expected(
    decoded_name: str,
    expected_names: Collection[str],
) -> str:
    if decoded_name in expected_names:
        return decoded_name

    try:
        raw_name = decoded_name.encode("cp437")
        utf8_name = raw_name.decode("utf-8")
    except (UnicodeEncodeError, UnicodeDecodeError):
        return decoded_name

    if "\x00" in utf8_name or utf8_name not in expected_names:
        return decoded_name
    return utf8_name


def repair_utf8_name_flags(archive_path: str | pathlib.Path) -> list[str]:
    """Repair AAPT ZIP entries whose UTF-8 names were emitted without bit 11.

    The operation only flips the UTF-8 flag in matching local and central
    headers. Entry bytes, offsets, alignment, compression, and CRCs stay
    unchanged.
    """

    path = pathlib.Path(archive_path)
    repaired_names: list[str] = []
    patches: list[tuple[int, int]] = []

    with path.open("r+b") as archive:
        archive.seek(0, 2)
        archive_size = archive.tell()
        tail_size = min(
            archive_size,
            _END_OF_CENTRAL_DIRECTORY_SIZE + _MAX_ZIP_COMMENT_BYTES,
        )
        archive.seek(archive_size - tail_size)
        tail = archive.read(tail_size)
        eocd_index = tail.rfind(_END_OF_CENTRAL_DIRECTORY)
        if eocd_index < 0 or eocd_index + _END_OF_CENTRAL_DIRECTORY_SIZE > len(tail):
            raise ValueError("ZIP end-of-central-directory record is missing")

        (
            _signature,
            disk_number,
            central_disk_number,
            entries_on_disk,
            entry_count,
            central_size,
            central_offset,
            comment_length,
        ) = struct.unpack_from("<4s4H2LH", tail, eocd_index)
        if disk_number != 0 or central_disk_number != 0 or entries_on_disk != entry_count:
            raise ValueError("multi-disk ZIP archives are not supported")
        if (
            entry_count == 0xFFFF
            or central_size == 0xFFFFFFFF
            or central_offset == 0xFFFFFFFF
        ):
            raise ValueError("ZIP64 APK archives are not supported")
        if eocd_index + _END_OF_CENTRAL_DIRECTORY_SIZE + comment_length != len(tail):
            raise ValueError("ZIP end-of-central-directory comment length is invalid")
        if central_offset + central_size > archive_size:
            raise ValueError("ZIP central directory is outside the archive")

        central_position = central_offset
        for _ in range(entry_count):
            central_entry_offset = central_position
            archive.seek(central_position)
            central_header = archive.read(46)
            if len(central_header) != 46 or central_header[:4] != _CENTRAL_DIRECTORY_HEADER:
                raise ValueError("ZIP central-directory header is invalid")

            central_flags = struct.unpack_from("<H", central_header, 8)[0]
            name_length = struct.unpack_from("<H", central_header, 28)[0]
            extra_length = struct.unpack_from("<H", central_header, 30)[0]
            entry_comment_length = struct.unpack_from("<H", central_header, 32)[0]
            local_header_offset = struct.unpack_from("<L", central_header, 42)[0]
            raw_name = archive.read(name_length)
            if len(raw_name) != name_length:
                raise ValueError("ZIP central-directory filename is truncated")

            central_position += 46 + name_length + extra_length + entry_comment_length
            if not raw_name or all(byte < 0x80 for byte in raw_name):
                continue
            try:
                decoded_name = raw_name.decode("utf-8")
            except UnicodeDecodeError:
                continue
            if "\x00" in decoded_name:
                raise ValueError("ZIP filename contains NUL")

            archive.seek(local_header_offset)
            local_header = archive.read(30)
            if len(local_header) != 30 or local_header[:4] != _LOCAL_FILE_HEADER:
                raise ValueError("ZIP local-file header is invalid")
            local_flags = struct.unpack_from("<H", local_header, 6)[0]
            local_name_length = struct.unpack_from("<H", local_header, 26)[0]
            archive.seek(local_header_offset + 30)
            local_raw_name = archive.read(local_name_length)
            if local_raw_name != raw_name:
                raise ValueError("ZIP local and central filenames differ")

            changed = False
            if central_flags & _UTF8_FLAG == 0:
                patches.append((central_entry_offset + 8, central_flags | _UTF8_FLAG))
                changed = True
            if local_flags & _UTF8_FLAG == 0:
                patches.append((local_header_offset + 6, local_flags | _UTF8_FLAG))
                changed = True
            if changed:
                repaired_names.append(decoded_name)

        if central_position != central_offset + central_size:
            raise ValueError("ZIP central-directory size does not match its entries")

        for offset, flags in patches:
            archive.seek(offset)
            archive.write(struct.pack("<H", flags))
        archive.flush()

    return repaired_names
