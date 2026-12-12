+++
format = "blog-entry/1"
id = "01jfz3k2q8m4v7x9b2c5d8e1f0"
module = "core.blog@1"
date = 2026-12-11
tags = ["margins", "sources"]
series = "on-writing"
part = 2
description = "Why margin notes help, with sources."
+++
::: title
Margins and []{ann-start=t1}sources[]{ann-end=t1}
:::
::: body
[]{anchor-block=claim}Margin notes help readers ![p. 45](cite:smith2020), though []{ann-start=n1}some disagree ![](cite:doe2021)[]{ann-end=n1}.

[]{anchor-start=defn}A margin is the space []{ann-start=n2}beside the text[]{anchor-end=defn}, where notes live[]{ann-end=n2} ![p. 45](cite:smith2020).

An earlier post said it best:

![](tx:01jfz3k2q8m4v7x9b2c5d8e1f9#margins)

And one essay puts it this way:

![](ex:q1)
:::
::: notes
[^t1]: Each source is listed at the end.
[^n1]: Covers a citation whole.
[^n2]: Crossed by the anchor `defn`.
:::
::: references
[smith2020]
type = "book"
title = "Margins and Meaning"
author = [{family = "Smith", given = "Jane"}]
issued = {date-parts = [[2020]]}

[doe2021]
type = "article-journal"
title = "Notes on Notes"
author = [{family = "Doe", given = "John"}]
issued = {date-parts = [[2021]]}

[essay2025]
type = "webpage"
title = "Thinking in the Margin"
author = [{family = "Rivera", given = "Ana"}]
issued = {date-parts = [[2025]]}
URL = "https://example.org/essay"
:::
::: excerpts
[q1]
ref = "essay2025"
source = "https://example.org/essay"
captured = 2026-12-10T14:03:00Z
html = '''<p>The margin is where readers think.</p>'''

[q1.selector.quote]
exact = "is where readers think"
prefix = "The margin "
suffix = "."

[q1.selector.position]
start = 1042
end = 1064

[q1.selector.range]
startContainer = "/main[1]/p[3]"
startOffset = 11
endContainer = "/main[1]/p[3]"
endOffset = 33

[q1.document]
title = "Thinking in the Margin"
canonical = "https://example.org/essay"
:::
