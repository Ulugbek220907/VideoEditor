#!/usr/bin/env python3
"""Makes crates/core/assets/person.bin, what the app tells people from their
background with.

It is Google's MediaPipe "Selfie Segmentation" (Apache licence 2.0, 0.1
million numbers), a small network that looks at a picture of 256 by 256
points and says for each how likely it is part of a person:

    pip download --no-deps tflite flatbuffers numpy
    curl -O https://storage.googleapis.com/mediapipe-models/image_segmenter/selfie_segmenter/float16/latest/selfie_segmenter.tflite
    python3 tools/person_model.py selfie_segmenter.tflite crates/core/assets/person.bin

The file: "PERSON1\\0", the number of tables, their lengths, their numbers (16
bit floats), the number of steps, and for each step its kind, what it makes,
what it takes (one or two), its two tables and its stride, all 16 bit numbers.
"""
import struct, sys
import numpy as np
import tflite
from tflite.BuiltinOperator import BuiltinOperator

KINDS = {"CONV_2D": 0, "DEPTHWISE_CONV_2D": 1, "RELU": 2, "HARD_SWISH": 3, "LOGISTIC": 4, "AVERAGE_POOL_2D": 5, "ADD": 6, "MUL": 7, "RESIZE_BILINEAR": 8, "CUSTOM": 9}
NAMES = {v: k for k, v in vars(BuiltinOperator).items() if isinstance(v, int)}

model = tflite.Model.GetRootAsModel(open(sys.argv[1], "rb").read(), 0)
graph = model.Subgraphs(0)
tables, steps, numbered, renamed = [], [], {}, {}


def shape(i):
    return graph.Tensors(i).ShapeAsNumpy().tolist()


def number(i):
    """Results are numbered in the order they are made; 0 is the picture."""
    i = renamed.get(i, i)
    return numbered.setdefault(i, len(numbered))


def table(i, order=None):
    i = renamed.get(i, i)
    t = graph.Tensors(i)
    assert t.Type() == 1, "16 bit floats"
    data = model.Buffers(t.Buffer()).DataAsNumpy().view(np.float16).reshape(shape(i))
    tables.append((data if order is None else data.transpose(order)).tobytes())
    return len(tables) - 1


number(graph.Inputs(0))
for i in range(graph.OperatorsLength()):
    op = graph.Operators(i)
    code = model.OperatorCodes(op.OpcodeIndex())
    name = NAMES[max(code.BuiltinCode(), code.DeprecatedBuiltinCode())]
    takes, makes = op.InputsAsNumpy().tolist(), op.OutputsAsNumpy().tolist()
    if name == "DEQUANTIZE":
        renamed[makes[0]] = takes[0]
        continue
    options, stride = op.BuiltinOptions(), 1
    if name in ("CONV_2D", "DEPTHWISE_CONV_2D"):
        o = tflite.Conv2DOptions() if name == "CONV_2D" else tflite.DepthwiseConv2DOptions()
        o.Init(options.Bytes, options.Pos)
        stride = o.StrideW()
        assert o.FusedActivationFunction() == 0 and o.DilationWFactor() == 1 and stride == o.StrideH()
        # Sizes: made, high, wide, taken. The app wants what is made last.
        w, b = table(takes[1], (1, 2, 3, 0) if name == "CONV_2D" else None), table(takes[2])
        size = shape(renamed.get(takes[1], takes[1]))[1]
        assert o.Padding() == 0 or size == 1
        steps.append((KINDS[name], number(takes[0]), 0, number(makes[0]), w, b, stride))
        continue
    if name == "CUSTOM":
        assert code.CustomCode() == b"Convolution2DTransposeBias" and shape(renamed.get(takes[1], takes[1]))[:3] == [1, 2, 2]
        steps.append((KINDS[name], number(takes[0]), 0, number(makes[0]), table(takes[1]), table(takes[2]), 2))
        continue
    if name == "RESIZE_BILINEAR":
        o = tflite.ResizeBilinearOptions()
        o.Init(options.Bytes, options.Pos)
        assert o.HalfPixelCenters() and not o.AlignCorners() and shape(makes[0])[1] == 2 * shape(takes[0])[1]
    if name == "AVERAGE_POOL_2D":
        assert shape(makes[0])[1:3] == [1, 1]
    two = number(takes[1]) if name in ("ADD", "MUL") else 0
    steps.append((KINDS[name], number(takes[0]), two, number(makes[0]), 0, 0, 1))

with open(sys.argv[2], "wb") as f:
    f.write(b"PERSON1\0" + struct.pack("<H", len(tables)))
    f.write(b"".join(struct.pack("<I", len(t) // 2) for t in tables) + b"".join(tables))
    f.write(struct.pack("<H", len(steps)) + b"".join(struct.pack("<7H", *s) for s in steps))
print(len(tables), "tables,", sum(len(t) for t in tables) // 2, "numbers,", len(steps), "steps")
