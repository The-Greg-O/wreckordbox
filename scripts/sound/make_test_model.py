"""Make the tiny stand-in sound model the tests measure with.

    python scripts/sound/make_test_model.py crates/wreckordbox-sound-model/tests/fixtures/tiny-sound-model.onnx

It has the real model's shape and none of its weights: `input_features`
[batch, 1, 1001, 64] in, `embedding` [batch, 64] out, each vector of length
1. A window's vector is its mean level in each mel band with the window's
own mean taken off, so windows with the same balance of low and high sound
alike and a bass tone and a hiss do not. It names itself
`wreckordbox-sound/tiny-test`. Needs only the `onnx` package.
"""

import sys

import numpy as np
import onnx
from onnx import TensorProto, helper, numpy_helper

NAME = "wreckordbox-sound/tiny-test"
DIMENSIONS = 64


def main():
    path = sys.argv[1]
    # Silence has no direction of its own: this gives it one.
    nudge = np.zeros((1, DIMENSIONS), dtype=np.float32)
    nudge[0, 0] = 1e-3
    nodes = [
        helper.make_node("ReduceMean", ["input_features"], ["bands"], axes=[1, 2], keepdims=0),
        helper.make_node("ReduceMean", ["bands"], ["level"], axes=[1], keepdims=1),
        helper.make_node("Sub", ["bands", "level"], ["centred"]),
        helper.make_node("Add", ["centred", "nudge"], ["nudged"]),
        helper.make_node("LpNormalization", ["nudged"], ["embedding"], axis=1, p=2),
    ]
    graph = helper.make_graph(
        nodes,
        "tiny-sound-model",
        [helper.make_tensor_value_info("input_features", TensorProto.FLOAT, ["batch", 1, 1001, 64])],
        [helper.make_tensor_value_info("embedding", TensorProto.FLOAT, ["batch", DIMENSIONS])],
        [numpy_helper.from_array(nudge, "nudge")],
    )
    model = helper.make_model(graph, opset_imports=[helper.make_opsetid("", 17)], producer_name="wreckordbox")
    model.ir_version = 8
    for key, value in (("wreckordbox.sound.model", NAME), ("wreckordbox.sound.dimensions", str(DIMENSIONS))):
        entry = model.metadata_props.add()
        entry.key, entry.value = key, value
    onnx.checker.check_model(model)
    onnx.save(model, path)


if __name__ == "__main__":
    main()
