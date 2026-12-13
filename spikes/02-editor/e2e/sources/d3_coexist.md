+++
format = "blog-entry/1"
+++
::: title
Coexist
:::
::: body
[]{anchor-block=intro}Some []{ann-start=a}text with []{anchor-start=inner}an anchor[]{anchor-end=inner} and ![p. 3](cite:smith2020)[]{ann-end=a} end.

[]{ann-start=b}![](tx:01jfz3k2q8m4v7x9b2c5d8e1f9#margins)[]{ann-end=b}

[]{ann-start=c}Run []{anchor-start=k}`x()`[]{anchor-end=k} now[]{ann-end=c}.
:::
::: notes
[^a]: Covers a citation and contains an anchor.
[^b]: Covers an embed.
[^c]: Covers text and code; the anchor covers the code.
:::
::: references
[smith2020]
type = "book"
title = "Margins and Meaning"
author = [{family = "Smith", given = "Jane"}]
issued = {date-parts = [[2020]]}
:::
