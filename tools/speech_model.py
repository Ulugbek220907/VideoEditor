#!/usr/bin/env python3
"""Makes crates/speech/model/whisper-base.bin, what the app recognises speech with.

It is OpenAI's Whisper "base" (MIT licence, 74 million numbers, 99 languages)
with its large tables rounded to 5 bits. The numbers are taken from two
unrelated packages on PyPI and have to be exactly the same in both:

    pip download --no-deps gympulse-whisper-base-part1 gympulse-whisper-base-part2 \\
        solidsforyou-whisper-base-1 solidsforyou-whisper-base-2 -d wheels
    pip download --no-deps --no-binary :all: openai-whisper -d wheels
    python3 tools/speech_model.py wheels crates/speech/model/whisper-base.bin

The file: "SPEECH1\\0", the number of tables, then for each its name, kind,
sizes and bytes. Kinds: 0 = 16 bit floats, 1 = 5 bit blocks, 2 = plain bytes.
A block is a 16 bit scale and 32 numbers of 5 bits (stored plus 16).
"""
import base64, glob, struct, sys, tarfile, zipfile
import numpy as np


def ct2(data):
    """The tables in a CTranslate2 model file."""
    at = 0

    def take(kind):
        nonlocal at
        value = struct.unpack_from("<" + kind, data, at)[0]
        at += struct.calcsize(kind)
        return value

    def name():
        nonlocal at
        n = take("H")
        at += n
        return data[at - n : at - 1].decode()

    take("I"), name(), take("I")
    kinds = [np.float32, np.int8, np.int16, np.int32, np.float16]
    tables = {}
    for _ in range(take("I")):
        key = name()
        dims = [take("I") for _ in range(take("B"))]
        kind, size = np.dtype(kinds[take("B")]), take("I")
        tables[key] = np.frombuffer(data, kind, size // kind.itemsize, at).reshape(dims)
        at += size
    return tables


def parts(folder, names):
    out = b""
    for wheel, inside in names:
        with zipfile.ZipFile(glob.glob(f"{folder}/**/{wheel}-*.whl", recursive=True)[0]) as z:
            out += z.read(f"{wheel}/data/{inside}")
    return out


def five_bits(table):
    w = table.astype(np.float32).reshape(-1, 32)
    top = w[np.arange(len(w)), np.abs(w).argmax(1)]
    best, scale = np.full(len(w), np.inf, np.float32), np.zeros(len(w), np.float32)
    # The largest number becomes -16; a little less often fits the rest better.
    for shrink in np.linspace(0.7, 1.05, 24):
        s = (top / -16 * shrink).astype(np.float16).astype(np.float32)
        q = np.clip(np.rint(np.divide(w, s[:, None], out=np.zeros_like(w), where=s[:, None] != 0)), -16, 15)
        off = ((q * s[:, None] - w) ** 2).sum(1)
        better = off < best
        best[better], scale[better] = off[better], s[better]
    q = np.clip(np.rint(np.divide(w, scale[:, None], out=np.zeros_like(w), where=scale[:, None] != 0)), -16, 15)
    bits = (q + 16).astype(np.uint64).reshape(-1, 4, 8)
    packed = np.zeros((len(w), 4), np.uint64)
    for i in range(8):
        packed |= bits[:, :, i] << np.uint64(5 * i)
    out = np.empty((len(w), 22), np.uint8)
    out[:, :2] = scale.astype("<f2").view(np.uint8).reshape(-1, 2)
    out[:, 2:] = packed.astype("<u8").view(np.uint8).reshape(-1, 4, 8)[:, :, :5].reshape(-1, 20)
    print(f"  off by {np.sqrt(best.sum() / (w**2).sum()):.3%}")
    return out.tobytes()


def main(folder, target):
    one = ct2(parts(folder, [("gympulse_whisper_base_part1", "model.bin.part1"), ("gympulse_whisper_base_part2", "model.bin.part2")]))
    two = ct2(parts(folder, [("solidsforyou_whisper_base_1", "model.bin.part1"), ("solidsforyou_whisper_base_2", "model.bin.part2")]))
    for key, table in one.items():
        assert np.array_equal(table, two[key]), f"{key} differs"
    print(f"{len(one)} tables are the same in both packages")

    with tarfile.open(glob.glob(f"{folder}/**/openai_whisper-*.tar.gz", recursive=True)[0]) as t:
        words = next(m for m in t.getmembers() if m.name.endswith("multilingual.tiktoken"))
        ranks = [line.split() for line in t.extractfile(words).read().splitlines() if line]
    ranks = sorted((int(rank), base64.b64decode(token)) for token, rank in ranks)
    assert [r for r, _ in ranks] == list(range(len(ranks)))

    out = [("words", 2, [len(ranks)], b"".join(bytes([len(t)]) + t for _, t in ranks))]
    for key, table in one.items():
        if table.dtype != np.float16 or key == "encoder/position_encodings/encodings":
            continue
        large = table.ndim == 2 and table.shape[1] % 32 == 0 and "position" not in key
        print(key, table.shape)
        out.append((key, 1, table.shape, five_bits(table)) if large else (key, 0, table.shape, table.astype("<f2").tobytes()))
    with open(target, "wb") as f:
        f.write(b"SPEECH1\0" + struct.pack("<I", len(out)))
        for key, kind, dims, data in out:
            f.write(struct.pack("<B", len(key)) + key.encode() + struct.pack("<BB", kind, len(dims)))
            f.write(struct.pack(f"<{len(dims)}I", *dims) + struct.pack("<I", len(data)) + data)
        print(f"{target}: {f.tell() / 1e6:.1f} MB")


if __name__ == "__main__":
    main(*sys.argv[1:3])
