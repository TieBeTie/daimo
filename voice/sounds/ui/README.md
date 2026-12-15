# Interface sounds

Made for this program on 2026-11-22 with ffmpeg, our own: "glass", chosen by the author among three sets. Pure sine tones a fifth or a step apart, the second a little later, a glassy echo, cut above 3 kHz and below 150 Hz, every peak at −14 dBFS. No sound is longer than the author's former one for the same event.

| Sound | Tones, Hz | Length |
|---|---|---|
| mic_on, the start (F9) | 392, 494, 587, 784, 1175 rising, 98 + 147 swelling, high air | 2.8 s |
| mic_off | 587 then 392, down | 1.27 s |
| mic_pause | 440 | 0.22 s |
| mic_resume | 440 then 523 | 0.40 s |
| sent | 523 with its octave | 0.08 s |
| change | 659 with its octave | 0.18 s |
| error | 311 then 294, beating | 0.44 s |
| stop | 523 then 392 | 0.30 s |

A sound is remade with `ffmpeg -filter_complex "sine=f=392:d=0.9[a];sine=f=587:d=0.9,adelay=110|110[b];[a][b]amix,afade,aecho=0.7:0.6:180|260:0.4|0.25,lowpass,highpass"`, then its peak brought to −14 dB and its tail cut to its length.
