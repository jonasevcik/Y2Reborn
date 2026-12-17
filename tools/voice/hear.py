#!/usr/bin/env python3
"""Measure what the speech model hears for the names in names.tsv and the sentences in talk.tsv.

Each name and sentence is spoken by the macOS voices of its language (`say`), padded with 0.4 s of
silence as Reborn's recording is, and given to ZIPA through sherpa-onnx's Python package. The result
is a test file for the matcher, crates/reborn-core/src/voice_heard.tsv: language, voice, what was
said, the names it stands for, and the sounds heard. Only names and sounds go into it, no audio.

Usage (macOS, with `pip install sherpa-onnx numpy`):
  hear.py <ZIPA model folder> <scratch folder for the recordings> > crates/reborn-core/src/voice_heard.tsv
"""
import hashlib
import os
import subprocess
import sys
import wave

import numpy as np
import sherpa_onnx

HERE = os.path.dirname(os.path.abspath(__file__))
# Every installed macOS voice of the language; English names are also said by the Czech voice, the
# way a Czech listener says them.
VOICES = {
    'cs': ['Zuzana'],
    'sk': ['Laura'],
    'pl': ['Zosia'],
    'de': ['Anna', 'Eddy (German (Germany))'],
    'en': ['Daniel', 'Samantha', 'Zuzana'],
    'es': ['Mónica', 'Paulina'],
    'fr': ['Jacques', 'Flo (French (France))'],
    'it': ['Alice', 'Eddy (Italian (Italy))'],
    'ru': ['Milena'],
    'uk': ['Lesya'],
}
# The word "album" said before an album's name, where the matcher knows it.
ALBUM_WORD = {'cs', 'en'}
PAD = 6400  # 0.4 s at 16 kHz


def rows(name, columns):
    """The rows of a TSV file next to this script, short rows padded with empty columns."""
    with open(os.path.join(HERE, name), encoding='utf-8') as f:
        for line in f:
            line = line.rstrip('\n')
            if line and not line.startswith('#'):
                cells = line.split('\t')
                yield cells + [''] * (columns - len(cells))


def said():
    """(language, kind, artist, name, text) for everything to say."""
    for lang, kind, artist, name in rows('names.tsv', 4):
        if kind == 'artist':
            yield lang, 'artist', artist, '', artist
        elif kind == 'song':
            yield lang, 'song', artist, name, f'{artist} {name}'
            yield lang, 'title', artist, name, name
        elif kind == 'album':
            yield lang, 'album', artist, name, name
            yield lang, 'artist_album', artist, name, f'{artist} {name}'
            if lang in ALBUM_WORD:
                yield lang, 'album_word', artist, name, f'album {name}'
    for lang, sentence in rows('talk.tsv', 2):
        yield lang, 'talk', '', sentence, sentence


def main():
    model, scratch = sys.argv[1], sys.argv[2]
    recognizer = sherpa_onnx.OfflineRecognizer.from_zipformer_ctc(
        model=os.path.join(model, 'model.int8.onnx'),
        tokens=os.path.join(model, 'tokens.txt'),
        num_threads=4)
    print('# What ZIPA small (int8, sherpa-onnx %s) heard for tools/voice/names.tsv and talk.tsv, spoken by'
          % sherpa_onnx.__version__)
    print('# macOS voices (tools/voice/hear.py). Columns: language, voice, kind, artist, name, heard.')
    for lang, kind, artist, name, text in said():
        for voice in VOICES[lang]:
            key = hashlib.sha1(('%s\t%s' % (voice, text)).encode('utf-8')).hexdigest()[:16]
            path = os.path.join(scratch, key + '.wav')
            if not os.path.exists(path):
                subprocess.run(['say', '-v', voice, '-o', path, '--data-format=LEI16@16000', text], check=True)
            with wave.open(path) as w:
                audio = np.frombuffer(w.readframes(w.getnframes()), dtype=np.int16).astype(np.float32) / 32768
                rate = w.getframerate()
            silence = np.zeros(PAD, np.float32)
            stream = recognizer.create_stream()
            stream.accept_waveform(rate, np.concatenate([silence, audio, silence]))
            recognizer.decode_stream(stream)
            heard = stream.result.text.replace('\t', ' ').strip()
            print('\t'.join([lang, voice.split()[0], kind, artist, name, heard]), flush=True)


if __name__ == '__main__':
    main()
