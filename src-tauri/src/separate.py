"""Stem separation worker for recast.

Embedded in the Rust binary (stems.rs) and written next to the managed
Python environment at runtime. Speaks one JSON object per line on stdout:

  {"event": "progress", "stage": "download" | "separate", "value": 0..1}
  {"event": "done", "files": {"Vocals": "C:/.../x.wav", ...}}
  {"event": "error", "message": "..."}

Everything else (library logging, warnings) goes to stderr.

Modes, each using the best-scoring open model per stem (SDR from
audio-separator's model list, 0.47.0):

  vocals  Mel-Band RoFormer (Kim) -> Vocals (12.6 dB) + Instrumental
  four    vocals as above, then htdemucs_ft on the *instrumental*
          -> Drums (10.0), Bass (12.0), Other
  six     vocals as above, then htdemucs_6s on the instrumental
          -> Drums, Bass, Guitar, Piano, Other

Demucs alone scores 10.8 dB on vocals; letting the RoFormer take the
vocals first and Demucs split only what remains gives every stem the
strongest model available for it (the usual UVR "pipeline" approach).
"""

import argparse
import json
import os
import sys

VOCAL_MODEL = "vocals_mel_band_roformer.ckpt"
SPLIT_MODEL = {"four": "htdemucs_ft.yaml", "six": "htdemucs_6s.yaml"}

# Which pass is running, so per-pass tqdm fractions map onto one bar.
_phase = [0, 1]


def emit(obj):
    sys.stdout.write(json.dumps(obj) + "\n")
    sys.stdout.flush()


# audio-separator reports progress only through tqdm. Swap in a subclass
# *before* importing it, so its `from tqdm import tqdm` picks this up and
# every bar update becomes a progress line. Byte-unit bars are model
# downloads; the rest are the separation itself (per-chunk inference).
import tqdm as _tqdm_mod  # noqa: E402

_Base = _tqdm_mod.tqdm


class _Reporting(_Base):
    def __init__(self, *a, **kw):
        kw["file"] = sys.stderr
        super().__init__(*a, **kw)

    def update(self, n=1):
        r = super().update(n)
        if self.total:
            frac = min(self.n / self.total, 1.0)
            if self.unit in ("B", "iB"):
                emit({"event": "progress", "stage": "download", "value": frac})
            else:
                done, count = _phase
                emit({"event": "progress", "stage": "separate", "value": (done + frac) / count})
        return r


_tqdm_mod.tqdm = _Reporting
try:
    import tqdm.auto as _auto

    _auto.tqdm = _Reporting
except Exception:
    pass


def stem_of(path):
    """audio-separator names outputs "<input>_(<Stem>)_<model>.wav"."""
    name = os.path.basename(path)
    return name.split("_(", 1)[1].split(")", 1)[0] if "_(" in name else name


def run(sep, model, source):
    sep.load_model(model_filename=model)
    out = {}
    for f in sep.separate(source):
        path = f if os.path.isabs(f) else os.path.join(sep.output_dir, f)
        out[stem_of(path).lower()] = path
    return out


def main():
    p = argparse.ArgumentParser()
    p.add_argument("--input", required=True)
    p.add_argument("--mode", required=True, choices=["vocals", "four", "six"])
    p.add_argument("--out-dir", required=True)
    p.add_argument("--model-dir", required=True)
    args = p.parse_args()

    try:
        from audio_separator.separator import Separator

        sep = Separator(output_dir=args.out_dir, model_file_dir=args.model_dir, output_format="WAV", log_level=30)
        _phase[1] = 1 if args.mode == "vocals" else 2

        import numpy as np
        import soundfile as sf

        def read(path):
            return sf.read(path, dtype="float32", always_2d=True)[0]

        def write(name, data):
            path = os.path.join(args.out_dir, f"stem_{name}.wav")
            sf.write(path, data, 44100, subtype="FLOAT")
            return path

        # The Rust side hands over 44.1 kHz audio, the rate every model here
        # was trained at, so the stems line up sample for sample with it.
        mix = read(args.input)
        first = run(sep, VOCAL_MODEL, args.input)
        vocals = read(first["vocals"])
        n = min(len(mix), len(vocals))
        # Complements are derived by subtraction, not taken from the model.
        # Each model's "other"/"instrumental" output is its own estimate and
        # misses 4-7% of the signal (measured: the stems re-summed to only
        # 12 dB SNR against the mix). Subtracting keeps every model's primary
        # stems untouched and makes the stems sum back to the mix exactly,
        # so nothing is lost between them (UVR's "invert" approach).
        instrumental = mix[:n] - vocals[:n]
        files = {"Vocals": write("Vocals", vocals[:n])}

        if args.mode == "vocals":
            files["Instrumental"] = write("Instrumental", instrumental)
        else:
            _phase[0] = 1
            src = write("instrumental_src", instrumental)
            second = run(sep, SPLIT_MODEL[args.mode], src)
            rest = instrumental.copy()
            for stem, path in second.items():
                # Demucs' vocal stem is RoFormer leftovers, and "other" is
                # rebuilt below from whatever the named stems didn't take.
                if stem in ("vocals", "other"):
                    continue
                data = read(path)[:n]
                if len(data) < n:
                    data = np.pad(data, ((0, n - len(data)), (0, 0)))
                rest -= data
                files[stem.capitalize()] = write(stem.capitalize(), data)
            files["Other"] = write("Other", rest)

        emit({"event": "done", "files": files})
    except Exception as e:  # noqa: BLE001 - reported to the UI as-is
        emit({"event": "error", "message": f"{type(e).__name__}: {e}"})
        sys.exit(1)


if __name__ == "__main__":
    main()
