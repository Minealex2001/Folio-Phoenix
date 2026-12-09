import wave, array, random, math, sys
src, dst, snr = sys.argv[1], sys.argv[2], float(sys.argv[3])
w = wave.open(src); n = w.getnframes(); x = array.array('h', w.readframes(n)); p = w.getparams(); w.close()
rms = math.sqrt(sum(v*v for v in x if abs(v) > 300) / max(1, sum(1 for v in x if abs(v) > 300)))
sig = rms / (10 ** (snr/20)); random.seed(1)
lp = 0.0; out = array.array('h')
for v in x:
    lp = 0.95*lp + random.gauss(0, 1)  # brownish/low-passed noise, "room/fan" like
    nz = lp*0.3 + random.gauss(0, 0.5)
    out.append(max(-32768, min(32767, int(v + nz*sig*0.9))))
o = wave.open(dst, 'wb'); o.setparams(p); o.writeframes(out.tobytes()); o.close()
