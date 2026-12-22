# Third-party licenses

JIME's source code is licensed under the MIT License (see `LICENSE`).

The kana-kanji dictionary in `data/dictionary.tsv` is derived from the
open-source dictionary data of [Mozc](https://github.com/google/mozc)
(`src/data/dictionary_oss`), which is itself based on IPAdic and the Okinawa
dictionary. That data is compiled into the `jime` binary, `libjime`, and the
fcitx5 addon, so the notices below apply to every build of JIME as well as to
the source distribution.

SPDX: `BSD-3-Clause AND NAIST-2003` (plus public-domain data).

The text below is reproduced verbatim from Mozc's `LICENSE` file:

```text
Copyright 2010-2018, Google Inc.
All rights reserved.

Redistribution and use in source and binary forms, with or without
modification, are permitted provided that the following conditions are
met:

  * Redistributions of source code must retain the above copyright
    notice, this list of conditions and the following disclaimer.
  * Redistributions in binary form must reproduce the above
    copyright notice, this list of conditions and the following disclaimer
    in the documentation and/or other materials provided with the
    distribution.
  * Neither the name of Google Inc. nor the names of its
    contributors may be used to endorse or promote products derived from
    this software without specific prior written permission.

THIS SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS AND CONTRIBUTORS
"AS IS" AND ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT
LIMITED TO, THE IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR
A PARTICULAR PURPOSE ARE DISCLAIMED. IN NO EVENT SHALL THE COPYRIGHT
OWNER OR CONTRIBUTORS BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL,
SPECIAL, EXEMPLARY, OR CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT
LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES; LOSS OF USE,
DATA, OR PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON ANY
THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT
(INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE
OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.

---

Files: src/data/dictionary*

Copyright 2000, 2001, 2002, 2003 Nara Institute of Science
and Technology.  All Rights Reserved.

Use, reproduction, and distribution of this software is permitted.
Any copy of this software, whether in its original form or modified,
must include both the above copyright notice and the following
paragraphs.

Nara Institute of Science and Technology (NAIST),
the copyright holders, disclaims all warranties with regard to this
software, including all implied warranties of merchantability and
fitness, in no event shall NAIST be liable for
any special, indirect or consequential damages or any damages
whatsoever resulting from loss of use, data or profits, whether in an
action of contract, negligence or other tortuous action, arising out
of or in connection with the use or performance of this software.

A large portion of the dictionary entries
originate from ICOT Free Software.  The following conditions for ICOT
Free Software applies to the current dictionary as well.

Each User may also freely distribute the Program, whether in its
original form or modified, to any third party or parties, PROVIDED
that the provisions of Section 3 ("NO WARRANTY") will ALWAYS appear
on, or be attached to, the Program, which is distributed substantially
in the same form as set out herein and that such intended
distribution, if actually made, will neither violate or otherwise
contravene any of the laws and regulations of the countries having
jurisdiction over the User or the intended distribution itself.

NO WARRANTY

The program was produced on an experimental basis in the course of the
research and development conducted during the project and is provided
to users as so produced on an experimental basis.  Accordingly, the
program is provided without any warranty whatsoever, whether express,
implied, statutory or otherwise.  The term "warranty" used herein
includes, but is not limited to, any warranty of the quality,
performance, merchantability and fitness for a particular purpose of
the program and the nonexistence of any infringement or violation of
any right of any third party.

Each user of the program will agree and understand, and be deemed to
have agreed and understood, that there is no warranty whatsoever for
the program and, accordingly, the entire risk arising from or
otherwise connected with the program is assumed by the user.

Therefore, neither ICOT, the copyright holder, or any other
organization that participated in or was otherwise related to the
development of the program and their respective officials, directors,
officers and other employees shall be held liable for any and all
damages, including, without limitation, general, special, incidental
and consequential damages, arising out of or otherwise in connection
with the use or inability to use the program or any product, material
or result produced or otherwise obtained by using the program,
regardless of whether they have been advised of, or otherwise had
knowledge of, the possibility of such damages at any time during the
project or thereafter.  Each user will be deemed to have agreed to the
foregoing by his or her commencement of use of the program.  The term
"use" as used herein includes, but is not limited to, the use,
modification, copying and distribution of the program and the
production of secondary products from the program.

In the case where the program, whether in its original form or
modified, was distributed or delivered to or received by a user from
any person, organization or entity other than ICOT, unless it makes or
grants independently of ICOT any specific warranty to the user in
writing, such person, organization or entity, will also be exempted
from and not be held liable to the user for any such damages as noted
above as far as the program is concerned.

---

Files: src/data/dictionary*

Public Domain Dataです。使用・変更・配布に関しては一切の制限をつけません。
商品などに組み込むことも自由に行なってください。すでにいくつかの辞書には沖縄辞書が採用されています。
勝手ながら、沖縄辞書に寄贈された辞書も in the Public Domain' 扱いとさせていただきます。
```

---

## Tatoeba sentences (CC BY 2.0 FR)

`data/learned_costs.tsv` holds cost corrections learned from Japanese example
sentences in the [Tatoeba](https://tatoeba.org) corpus, and
`eval/tatoeba_dev.tsv` and `eval/tatoeba_test.tsv` contain Tatoeba sentences.
The corrections are compiled into every build of JIME.

Tatoeba sentences are © their authors, who are named in
[eval/TATOEBA_CREDITS.md](https://github.com/takumiymd/jime/blob/main/eval/TATOEBA_CREDITS.md),
and licensed under the
[Creative Commons Attribution 2.0 France](https://creativecommons.org/licenses/by/2.0/fr/)
license (CC BY 2.0 FR). Changes: sentences were filtered, split at sentence
ends, given machine-generated kana readings (MeCab with UniDic), and in
`data/learned_costs.tsv` reduced to statistics about word choices. See
`eval/README.md` for how the files are made.

---

## The Kanaformer model (`kanaformer.bin`)

The model file is attached to JIME's releases rather than kept in this repository
(`make model` downloads it; `data/kanaformer.sha256` is its checksum). Its weights are
MIT-licensed, © Takumi Yamada, like JIME's source code. It was trained from scratch, not
derived from another model, on:

- **FineWeb-2** by Hugging Face, Japanese subset (`jpn_Jpan`), made available under the
  [Open Data Commons Attribution License (ODC-By) v1.0](https://opendatacommons.org/licenses/by/1-0/)
  and subject to [Common Crawl's terms of use](https://commoncrawl.org/terms-of-use).
  Changes: a sample of the data was taken, documents from Wikipedia and its mirrors were
  removed, documents were split into sentences, sentences were filtered and given
  machine-generated kana readings (MeCab with UniDic).
- **Tatoeba** sentences (CC BY 2.0 FR, as described above), with the same kind of readings.
- **Sentences written by Claude** (Anthropic) for JIME, in `training/claude_sentences.tsv`,
  each built around a word pair JIME had confused.

The model contains no copy of these texts; it holds 26.6 million learned numbers.

