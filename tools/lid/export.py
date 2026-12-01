import json, os, numpy as np, torch, soundfile as sf, onnxruntime as ort
from speechbrain.inference.classifiers import EncoderClassifier
ec = EncoderClassifier.from_hparams(source="speechbrain/lang-id-voxlingua107-ecapa", savedir="sb-ecapa", run_opts={"device": "cpu"})
m = ec.mods
class ConvSTFT(torch.nn.Module):
    """torch.stft(n_fft=400, hop=160, hamming, center, constant pad, onesided) as a conv:
    exportable to ONNX (the STFT op does not take complex output)."""
    def __init__(s, ref):
        super().__init__()
        n = ref.n_fft; s.n = n; s.hop = ref.hop_length
        w = ref.window  # win_length == n_fft here
        k = torch.arange(n // 2 + 1)[:, None].float(); t = torch.arange(n)[None].float()
        ang = 2 * torch.pi * k * t / n
        s.register_buffer("kr", (torch.cos(ang) * w)[:, None, :])
        s.register_buffer("ki", (-torch.sin(ang) * w)[:, None, :])
    def forward(s, x):  # [B, N] -> [B, T, F, 2]
        x = torch.nn.functional.pad(x[:, None, :], (s.n // 2, s.n // 2))
        re = torch.nn.functional.conv1d(x, s.kr, stride=s.hop); im = torch.nn.functional.conv1d(x, s.ki, stride=s.hop)
        return torch.stack([re, im], -1).transpose(2, 1)
orig = m.compute_features.compute_STFT
y = torch.randn(1, 16000)
with torch.no_grad():
    print("conv STFT vs torch.stft max diff", float((ConvSTFT(orig)(y) - orig(y)).abs().max()), "shape", tuple(orig(y).shape))
m.compute_features.compute_STFT = ConvSTFT(orig)
class Lid(torch.nn.Module):
    def __init__(s):
        super().__init__(); s.f = m.compute_features; s.e = m.embedding_model; s.c = m.classifier
    def forward(s, wav):  # wav [1, N] float32 16 kHz
        feats = s.f(wav)
        feats = feats - feats.mean(dim=1, keepdim=True)  # InputNormalization sentence, no std
        emb = s.e(feats)
        return s.c(emb).squeeze(1)  # [1, 107] log-probs
lid = Lid().eval()
labels = [ec.hparams.label_encoder.decode_ndim(i).split(":")[0].strip() for i in range(107)]
x = torch.randn(1, 24000) * 0.1
with torch.no_grad():
    ref = ec.classify_batch(x)[0]; mine = lid(x)
print("wrapper vs speechbrain max diff", float((ref - mine).abs().max()))
os.makedirs("onnx", exist_ok=True)
torch.onnx.export(lid, (x,), "onnx/lid.onnx", input_names=["wav"], output_names=["logp"],
                  dynamic_axes={"wav": {1: "n"}}, opset_version=17, dynamo=False)
from onnxruntime.quantization import quantize_dynamic, QuantType
import onnx
# the front end (STFT kernels, filterbank) stays in float: quantized, it changed the answers
front = [n.name for n in onnx.load("onnx/lid.onnx").graph.node if n.name.startswith("/f/")]
quantize_dynamic("onnx/lid.onnx", "onnx/lid.q8.onnx", weight_type=QuantType.QInt8, per_channel=True, nodes_to_exclude=front)
open("onnx/labels.txt", "w").write("\n".join(labels) + "\n")
clips = json.load(open("data/clips.json"))[::5]
for name in ("lid.onnx", "lid.q8.onnx"):
    s = ort.InferenceSession(f"onnx/{name}", providers=["CPUExecutionProvider"])
    same = 0; md = 0
    for c in clips:
        w, _ = sf.read(c["wav"], dtype="float32"); w = w[: 16000 * 3][None]
        with torch.no_grad(): r = lid(torch.from_numpy(w)).numpy()[0]
        o = s.run(None, {"wav": w})[0][0]
        same += r.argmax() == o.argmax(); md = max(md, float(np.abs(np.exp(r) - np.exp(o)).max()))
    print(name, os.path.getsize(f"onnx/{name}") // 1_000_000, "MB; same top", same, "/", len(clips), "max prob diff", round(md, 4))
