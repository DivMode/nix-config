# Choosing a local speech model for English coding dictation

1 January 2027

Keep **Cohere Transcribe 2** for short coding instructions. In this sample it
matched more whole prompts than the other local models. Nano makes sense when
speed matters most. Voxtral Small 24B recovered eight more technical terms
than Cohere, but took about nine times as long. Cohere with T3 cleanup
recovered the most terms of the combinations tested.

For paths, flags and version numbers, the extra wait for cleanup can be
worthwhile. Among the speech models alone, the two Voxtral models led on
verbatim technical values.

## Short instructions

We replayed the first 100 test recordings in
[Tech Sentences](https://huggingface.co/datasets/danielrosehill/Tech-Sentences/tree/8c5be2aa9dfcff973d377e21596fced4ceb61b80)
in metadata order. One speaker recorded 80 clips on a OnePlus Nord 3 5G
and 20 on a ThinkPad E15 Gen 3, using each device's internal microphone.
The 11 minutes of speech include 167 labeled technical terms. The median
clip lasts 5.46 seconds.

| Speech model | Full prompts / 100 | Terms / 167 | Median time |
| --- | ---: | ---: | ---: |
| Cohere Transcribe 2 | 64 | 136 | 102 ms |
| Voxtral Small 24B | 59 | 144 | 973 ms |
| Whisper Large v3 | 55 | 132 | 282 ms |
| Cohere Transcribe 2 Nano | 54 | 133 | 49 ms |
| Voxtral Mini 3B | 52 | 135 | 297 ms |
| Qwen3-ASR 1.7B | 48 | 125 | 183 ms |
| Fluid Speech Pro | 48 | 127 | 59 ms |
| Parakeet Unified English 0.6B | 46 | 124 | 71 ms |
| Canary-Qwen 2.5B | 44 | 129 | 161 ms |

On the **80 phone recordings alone**, Cohere and Voxtral Small were nearly
tied on whole prompts (53 and 52). Voxtral Small matched more technical
terms (123 of 138 versus 113), but its median response took 1,052 ms versus
109 ms for Cohere. That speed difference favors Cohere for everyday mobile
dictation. A different voice or an iPhone microphone could change the ranking.

A whole prompt matches when the output and the reference have the same
letters and digits in order, ignoring case. Terms count once per label when
present in the matching clip, ignoring case, spacing and punctuation and
requiring a word boundary on each side. These counts measure different things.
A harmless spelling difference can lose a whole prompt. Correctly hearing a
name doesn't guarantee usable command syntax.

## Long technical messages

For a second check we used all 55 recordings in the technical IT and development
subset of [VoiceCodeBench](https://huggingface.co/datasets/besimple-ai/voice-code-bench/tree/8edfa398aa5575816d940793e4e2b8c6430184da).
They cover 42 speaker IDs and 64 minutes of English. We counted each of the
260 target values once if it appeared verbatim in the right transcript, with
no adjacent letter or digit. Case, spaces and punctuation matter for this
test. For example, saying a flag in words can convey the intended meaning
without producing a usable flag.

| Speech model | Values / 260 |
| --- | ---: |
| Voxtral Mini 3B | 99 |
| Voxtral Small 24B | 97 |
| Canary-Qwen 2.5B | 71 |
| Parakeet Unified English 0.6B | 71 |
| Cohere Transcribe 2 | 59 |
| Cohere Transcribe 2 Nano | 59 |
| Fluid Speech Pro | 56 |
| Whisper Large v3 | 49 |
| Qwen3-ASR 1.7B | 34 |

Only two values separated Voxtral Mini and Small. The published benchmark
uses a different scorer. Our literal check misses equivalent spellings and can
give credit for a value that appears alongside a contradictory one. Check
commands before running them.

## What cleanup changes

We passed each app's transcripts to its own cleanup endpoint as a second step.
T3 used its default prompt with an empty draft and no custom words.
Its [post-processing endpoint](https://github.com/pingdotgg/t3code/blob/v0.1.18/apps/server/src/speech/postProcessing.ts)
sent text to the configured provider. The server trace showed Codex and
a spot check of the cleanup process showed `gpt-6-luna` at low reasoning
effort. FluidVoice ran Fluid 1.1 Ripple locally.

| Pair | Prompts / 100 | Terms / 167 | Values / 260 | Added time, short / long |
| --- | ---: | ---: | ---: | ---: |
| Cohere 2 with T3 cleanup | 68 | 148 | 176 | 4.75 s / 6.64 s |
| Fluid Speech Pro with Ripple | 47 | 126 | 84 | 46 ms / 109 ms |

T3 cleanup retained all 59 values Cohere already had and recovered 117 more.
The tradeoff is several seconds of waiting. For frequent short instructions,
the gain was only four more complete matches per 100. Ripple helped with
long technical values but didn't improve the short results. Feeding the
same 100 short Cohere transcripts to Ripple through FluidVoice yielded
62 whole matches and 135 terms.

We also checked text alone on 36 English examples from the
[dictation cleanup benchmark](https://github.com/AbhishekBarali/dictation-cleanup-dataset/blob/a587a62960bc40b24c717c2524d03062c9208ffa/benchmark-123.jsonl)
in the retraction, clarification and no-op categories. Both handled a
corrected meeting time. T3 kept a canceled action in one example, while
Ripple contradicted itself about a requested row count in another. Neither
returned any of the 19 unchanged references byte for byte. Formatting changes
alone can account for a mismatch.

In [T3 Code 0.1.18 on mobile](https://github.com/pingdotgg/t3code/blob/v0.1.18/apps/mobile-nitro/src/state/voice.ts),
the remote dictation route uploads audio with the
[default transcription options](https://github.com/pingdotgg/t3code/blob/v0.1.18/packages/contracts/src/speech.ts).
Filler removal and silence filtering are on. The
[mobile controller](https://github.com/pingdotgg/t3code/blob/v0.1.18/apps/mobile-nitro/src/features/voice/voiceSession.ts)
doesn't request the separate text cleanup pass measured here. Selecting the
same speech model on two clients doesn't guarantee identical final text.

## How this compares with published results

- [Typd’s December Mac comparison](https://gettypd.app/blog/mac-speech-models-benchmark-december-2026/)
  measured 2.22% English word error for full Cohere, 2.90% for Nano and 3.01%
  for Fluid Speech Pro. It used 4-bit MLX for Cohere. The ordering is useful
  evidence, but the percentages measure individual words on other recordings.
- The [Open ASR Leaderboard](https://huggingface.co/spaces/hf-audio/open_asr_leaderboard)
  English short-form table on the research date also ranked full Cohere ahead
  of Nano and Fluid Speech Pro on word error. On VoiceCodeBench, Voxtral Small
  24B (2507) scored slightly higher than Cohere on entity matching.
  The [VoiceCodeBench paper](https://besimple.ai/assets/papers/voice-code-bench.pdf)
  explains why accurate prose can still contain the wrong identifiers.
- [Voice Standard Bench](https://www.assemblyai.com/blog/best-llms-dictation-cleanup)
  tests text cleanup separately from recognition, including the time spent
  waiting for the result. Its dictation inputs are synthetic.

## Repeating the comparison

Use an isolated T3 Code 0.1.18 server on Apple silicon with Metal. Take the
eight models with the lowest English error in the
[pinned catalog](https://github.com/pingdotgg/t3code/blob/v0.1.18/apps/server/src/speech/catalog.json).
Use the catalog weights, automatic language detection, no translation, no
custom words and the mobile defaults above. Send mono 16 kHz signed 16-bit
PCM to the voice transcription endpoint. For FluidVoice 1.6.16, send that
same audio as WAV to the app's
[file transcription endpoint](https://github.com/altic-dev/FluidVoice/blob/v1.6.16/Sources/Fluid/Services/LocalAPI/InferenceAPIController.swift)
with [Fluid Speech Pro](https://huggingface.co/FluidVoice-Labs/fluid-speech-pro-coreml).
Use a fresh profile with no personal dictionary.

Times are single-pass medians on a shared M5 Ultra after warming each model.
They cover the request to the Mac and the response over loopback. Recording,
upload from a phone and cold starts are outside the measurement. Small timing
differences can move with load. These are app-level comparisons, so the
runtime and preprocessing contribute to the results.
