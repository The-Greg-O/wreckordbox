"""Export the audio half of LAION-CLAP to ONNX for `wreckordbox sound measure`.

Run once by whoever hosts the model file, in a throwaway Python environment
outside the repository (torch, transformers, onnx, onnxruntime):

    python scripts/sound/export_clap_onnx.py OUT_DIR

Writes OUT_DIR/clap-music-speech-audio.onnx (weights inside the file) and
prints its size and SHA-256: the hash goes in
crates/wreckordbox-sound-model/src/export.sha256 (and its size in
EXPORT_BYTES beside it) when this export is the one to be fetched.

The graph takes `input_features` [batch, 1, 1001, 64] (the log-mel spectrogram `wreckordbox-sound` computes for
one 10 s window at 48 kHz) and returns `embedding` [batch, 512], already
projected and scaled to length 1: the same numbers as
`ClapModel.get_audio_features(...).pooler_output`. Its metadata names the
model (`wreckordbox.sound.model`) and the size of a vector
(`wreckordbox.sound.dimensions`); `wreckordbox` records the first as the
model a Sound profile was made with.

The checkpoint is `laion/larger_clap_music_and_speech` (code Apache-2.0,
weights CC0). Nothing this script writes belongs in the repository.
"""

import hashlib
import os
import sys

import numpy as np
import torch
from transformers import ClapModel

CHECKPOINT = "laion/larger_clap_music_and_speech"
FILE_NAME = "clap-music-speech-audio.onnx"


class AudioEmbedding(torch.nn.Module):
    def __init__(self, model):
        super().__init__()
        self.audio_model = model.audio_model
        self.audio_projection = model.audio_projection

    def forward(self, input_features):
        pooled = self.audio_model(input_features=input_features).pooler_output
        return torch.nn.functional.normalize(self.audio_projection(pooled), dim=-1)


def main():
    out_dir = sys.argv[1]
    os.makedirs(out_dir, exist_ok=True)
    path = os.path.join(out_dir, FILE_NAME)
    model = ClapModel.from_pretrained(CHECKPOINT).eval()
    wrapped = AudioEmbedding(model).eval()
    example = torch.randn(2, 1, 1001, 64)
    with torch.no_grad():
        torch.onnx.export(
            wrapped,
            (example,),
            path,
            input_names=["input_features"],
            output_names=["embedding"],
            dynamic_axes={"input_features": {0: "batch"}, "embedding": {0: "batch"}},
            opset_version=17,
            dynamo=False,
        )

    # Which model this is, read back by `wreckordbox-sound-model`.
    import onnx

    exported = onnx.load(path)
    for key, value in (("wreckordbox.sound.model", CHECKPOINT), ("wreckordbox.sound.dimensions", "512")):
        entry = exported.metadata_props.add()
        entry.key, entry.value = key, value
    onnx.save(exported, path)

    import onnxruntime

    session = onnxruntime.InferenceSession(path, providers=["CPUExecutionProvider"])
    for batch in (2, 1, 5):
        probe = torch.randn(batch, 1, 1001, 64)
        with torch.no_grad():
            want = wrapped(probe).numpy()
        got = session.run(None, {"input_features": probe.numpy()})[0]
        worst = float(np.abs(got - want).max())
        print(f"batch {batch}: largest difference from PyTorch {worst:.2e}")
        if worst > 1e-3:
            raise SystemExit("the exported graph does not agree with PyTorch")

    digest = hashlib.sha256()
    with open(path, "rb") as handle:
        for block in iter(lambda: handle.read(1 << 20), b""):
            digest.update(block)
    print(f"{path}\n{os.path.getsize(path)} bytes\nsha256 {digest.hexdigest()}")


if __name__ == "__main__":
    main()
