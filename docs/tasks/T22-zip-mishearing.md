# T22: the word "zip" is misheard

Status: open, waiting for the owner's own recordings. No code change yet.

## Report
Owner, 2026-12-22: "i was using the word "zip" and it could not understand properly".

## Findings (2026-12-22)
- No transcript evidence: release builds log at `info`, so transcripts are not in `%APPDATA%\FreeVoice\logs`.
  Set the `FREEVOICE_LOG` environment variable to `info,freevoice_lib=debug` to capture them.
- Clips: Windows SAPI David and Zira, 3 speaking rates, default settings (built-in hotwords, live beam 2, paste beam 4),
  through a temporary ignored test (not committed). Not the owner's voice or microphone, not the real hotkey path.
- In sentences ("put it in a zip", "zip the folder", "send me the zip file", "can you zip it..."): 24/24 correct
  in both modes. No post-processing rule rewrote "zip".
- "zip" alone: the model itself is unreliable, depending on the added silence: "Zip", "Zib", "Zeb", "Z", "Sip",
  "Snip", "See ya", "Yeah", "So".
- "zip" at the end with the audio cut short: cutting 40 to 160 ms often gives "Put it in as a" (David: from 40 ms at
  normal/fast rate, 160 ms at slow; Zira: at most "in a" at 160 ms, fast). Releasing the key early, or a short
  post-roll, can do this. v0.1.4 had a 200 ms post-roll; v0.1.5 has 250 ms (80 ms only after >= 200 ms of silence).
- VAD: several lone clips give no segment (`min_speech` 0.2 s). The app's short-utterance fallback in `finish_with`
  decodes them anyway if the unprocessed audio is 0.25 to 3 s. `simulate_live` lacks that fallback.
- Adding "zip" to My words is **not** a fix: lone clips can decode as "zip zip zip zip...", sentences were unchanged,
  and a sentence-initial "Zip" becomes lowercase "zip".

## Next
1. Owner records, in their own voice, with `uv run record.py --free` (in `bench/`), one take each:
   "zip" / "put it in a zip" / "zip the folder" / "send me the zip file"; and says what FreeVoice typed.
2. Run them with `live_on_wav` (`FV_WAV=...`) and compare. Only then decide on a fix.

## Possible follow-up
A short hotword can repeat itself on very short audio (seen with "zip" added as a hotword).

## Acceptance
- [ ] Failure reproduced on the owner's audio
- [ ] Root cause fixed or explained, with a table-driven test if code changes
