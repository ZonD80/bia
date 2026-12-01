# Call language identification: model export and benchmarks

How bia's call language identification (bia-speech `lid.rs`, `pipeline::LangState::call_lang`)
was chosen and how its model was made. Run everything from an empty work folder; the scripts read
`data/`, `tiny/`, `onnx/` and `sb-ecapa/` relative to it.

    python3 -m venv venv && venv/bin/pip install torch torchaudio speechbrain transformers soundfile numpy scipy sherpa-onnx onnx onnxruntime
    venv/bin/python -I <repo>/tools/lid/fetch.py data 30      # 240 clips: MInDS-14 phone calls (en ru es de fr pl zh, CC BY 4.0) + Common Voice fa
    mkdir tiny && (cd tiny && for f in tiny-encoder.int8.onnx tiny-decoder.int8.onnx tiny-tokens.txt; do curl -sLO https://huggingface.co/csukuangfj/sherpa-onnx-whisper-tiny/resolve/main/$f; done)
    mkdir -p src && cp <repo>/tools/lid/*.py src/
    venv/bin/python -I src/bench.py data tiny   # accuracy per clip length: open set / 8 languages / the call's pair
    venv/bin/python -I src/export.py            # onnx/lid.onnx (STFT as a conv) and lid.q8.onnx (front end in float), checked against PyTorch
    venv/bin/python -I src/onnxeval.py lid.onnx lid.q8.onnx
    venv/bin/python -I src/gate.py              # simulated calls: false "should I switch?" vs new languages found
    venv/bin/python -I src/route.py             # phrases transcribed in the right language, today's rule vs new

Results (2026-12-01, 30 clips per language, pair = the caller's language vs one other learned):

| 1.5 s phrase, pair    | right |
|-----------------------|-------|
| whisper-tiny (before) | 61%   |
| whisper-base, pair    | 79%   |
| SpeechBrain, pair     | 94%   |

Open set (all 107) SpeechBrain is poor on phone audio (Russian → Belarusian 29/30), so a new language
needs Whisper to name it and SpeechBrain to rate it above every learned one, 3 phrases / 6 s.
The packaged model (`lid/voxlingua107-ecapa.int8.onnx` + LICENSE.txt + README.md, tar.bz2) is
mirrored on the release `lid-models-2026-12-01`; builders/speech-prebuilt.sh pins its sha256.
