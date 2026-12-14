+++
format = "blog-entry/1"
+++
::: title
Annotations across items and quotes
:::
::: body
[]{anchor-block=steps}- first []{ann-start=a}step
- second step
- third[]{ann-end=a} step

[]{anchor-block=said}> They []{ann-start=b}said this
>
> and then that[]{ann-end=b}.

A paragraph []{ann-start=c}that runs

- into a list[]{ann-end=c}

| x | y |
| --- | --- |
| []{ann-start=d}cell[]{ann-end=d} | []{anchor-start=r}other[]{anchor-end=r} |
:::
::: notes
[^a]: Across three items.
[^b]: Across two paragraphs of a quote.
[^c]: From a paragraph into a list.
[^d]: Inside one table cell.
:::
