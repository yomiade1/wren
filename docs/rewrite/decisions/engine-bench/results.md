| Model | Threads | Disk MB | LS WER % | 60 s WER % | TTS WER % | RTF | Final, short (median / p90 s) | Final, 60 s clip (s) | First partial (median s) | Peak RAM MB | Load s |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| moonshine-base | 4 | 141 | 7.5 | 393.4 | 2.6 | 0.097 | 0.24 / 0.38 | 31.11 | n/a (batch) | 1016 | 1.5 |
| moonshine-tiny | 2 | 44 | 10.6 | 347.0 | 1.7 | 0.053 | 0.11 / 0.19 | 18.16 | n/a (batch) | 844 | 0.7 |
| moonshine-tiny | 4 | 44 | 10.6 | 347.0 | 1.7 | 0.062 | 0.16 / 0.27 | 18.92 | n/a (batch) | 846 | 0.6 |
| nemotron-stream | 4 | 662 | 5.4 | 5.3 | 4.3 | 1.471 | 1.03 / 2.73 (paced) | 4.53 (paced) | 1.11 | 786 | 3.6 |
| parakeet-110m | 2 | 136 | 4.6 | 6.0 | 0.9 | 0.037 | 0.18 / 0.29 | 2.88 | n/a (batch) | 743 | 1.5 |
| parakeet-110m | 4 | 136 | 4.6 | 6.0 | 0.9 | 0.041 | 0.21 / 0.31 | 2.87 | n/a (batch) | 745 | 1.5 |
| parakeet-v2 | 2 | 661 | 3.0 | 2.0 | 2.6 | 0.117 | 0.55 / 0.98 | 8.47 | n/a (batch) | 1616 | 3.4 |
| parakeet-v2 | 4 | 661 | 3.0 | 2.0 | 2.6 | 0.159 | 0.72 / 1.34 | 9.43 | n/a (batch) | 1616 | 5.7 |
| parakeet-v3 | 4 | 671 | 4.1 | 4.0 | 6.8 | 0.243 | 1.11 / 2.16 | 13.78 | n/a (batch) | 1627 | 4.8 |
| whisper-base.en-q5_1 | 2 | 60 | 9.5 | 10.6 | 1.7 | 0.415 | 2.67 / 3.05 | 11.74 | n/a (batch) | 258 | 0.2 |
| whisper-base.en-q5_1 | 4 | 60 | 9.5 | 10.6 | 1.7 | 0.321 | 1.63 / 3.66 | 6.63 | n/a (batch) | 260 | 0.2 |
| whisper-large-v3-turbo-q5_0 | 4 | 574 | 4.0 | 6.6 | 0.0 | 3.769 | 25.49 / 26.50 | 84.35 | n/a (batch) | 872 | 0.9 |
| whisper-small.en-q5_1 | 4 | 190 | 5.4 | 10.6 | 0.9 | 0.864 | 5.64 / 6.29 | 21.76 | n/a (batch) | 527 | 0.3 |
| whisper-tiny.en-q5_1 | 4 | 32 | 10.0 | 9.9 | 4.3 | 0.596 | 2.62 / 6.82 | 7.79 | n/a (batch) | 194 | 0.3 |

TTS samples (first three sentences):

- moonshine-base: `Hi Priya, can we move the design review to Thursday at 3:30?`
- moonshine-base: `Please send the invoice for $1200 to mark us by Friday.`
- moonshine-base: `The meeting with the Lagos team starts at 9:15 tomorrow morning.`
- moonshine-tiny: `Hi Priya, can we move the design review to Thursday at 3:30?`
- moonshine-tiny: `Please send the invoice for $1,200 to Marcus by Friday.`
- moonshine-tiny: `The meeting with the logos team starts at 9:15 tomorrow morning.`
- moonshine-tiny: `Hi Priya, can we move the design review to Thursday at 3:30?`
- moonshine-tiny: `Please send the invoice for $1,200 to Marcus by Friday.`
- moonshine-tiny: `The meeting with the logos team starts at 9:15 tomorrow morning.`
- nemotron-stream: `Priya, can we move the design review to Thursday at three thirty`
- nemotron-stream: `Please send the invoice for twelve hundred dollars to Marcus by Friday`
- nemotron-stream: `Meeting with the Lagos team starts at nine fifteen tomorrow morning`
- parakeet-110m: `Hi Priya, can we move the design review to Thursday at three thirty?`
- parakeet-110m: `Please send the invoice for twelve hundred dollars to Marcus by Friday.`
- parakeet-110m: `The meeting with the Lagos team starts at nine fifteen tomorrow morning.`
- parakeet-110m: `Hi Priya, can we move the design review to Thursday at three thirty?`
- parakeet-110m: `Please send the invoice for twelve hundred dollars to Marcus by Friday.`
- parakeet-110m: `The meeting with the Lagos team starts at nine fifteen tomorrow morning.`
- parakeet-v2: `Hi Priya, can we move the design review to Thursday at 3.30?`
- parakeet-v2: `Please send the invoice for$1,200 to Marcus by Friday.`
- parakeet-v2: `The meeting with the Lagos team starts at 9.15 tomorrow morning.`
- parakeet-v2: `Hi Priya, can we move the design review to Thursday at 3.30?`
- parakeet-v2: `Please send the invoice for$1,200 to Marcus by Friday.`
- parakeet-v2: `The meeting with the Lagos team starts at 9.15 tomorrow morning.`
- parakeet-v3: `Hi Priya, can we move the design review to Thursday at 330?`
- parakeet-v3: `Please send the invoice for$1200 to Marcus by Friday.`
- parakeet-v3: `The meeting with the Lagos team starts at 9.15 tomorrow morning.`
- whisper-base.en-q5_1: `Hi Priya, can we move the design review to Thursday at 3.30?`
- whisper-base.en-q5_1: `Please send the invoice for $1200 to Marcus by Friday.`
- whisper-base.en-q5_1: `The meeting with the Lagos team starts at 9.15 tomorrow morning.`
- whisper-base.en-q5_1: `Hi Priya, can we move the design review to Thursday at 3.30?`
- whisper-base.en-q5_1: `Please send the invoice for $1200 to Marcus by Friday.`
- whisper-base.en-q5_1: `The meeting with the Lagos team starts at 9.15 tomorrow morning.`
- whisper-large-v3-turbo-q5_0: `Hi Priya, can we move the design review to Thursday at 3.30?`
- whisper-large-v3-turbo-q5_0: `Please send the invoice for $1200 to Marcus by Friday.`
- whisper-large-v3-turbo-q5_0: `The meeting with the Lagos team starts at 9.15 tomorrow morning.`
- whisper-small.en-q5_1: `Hi Priya, can we move the design review to Thursday at 3.30?`
- whisper-small.en-q5_1: `Please send the invoice for $1200 to Marcus by Friday.`
- whisper-small.en-q5_1: `The meeting with the Lagos team starts at 9.15 tomorrow morning.`
- whisper-tiny.en-q5_1: `Hi Priya, can we move the design review to Thursday at 3.30?`
- whisper-tiny.en-q5_1: `Please send the invoice for $1200 to Marcus by Friday.`
- whisper-tiny.en-q5_1: `The meeting with the Logos team starts at 915 tomorrow morning.`
