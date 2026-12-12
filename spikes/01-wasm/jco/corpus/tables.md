# Tables

| Left | Center | Right | None |
|:-----|:------:|------:|------|
| a | b | c | d |
| `code | pipe` | \| escaped | **bold** | [l](https://example.org) |
| ragged | row |
| too | many | cells | here | extra | more |
| | | | |

Table without leading pipes:

a | b
--|--
1 | 2
3 | 4 |

| single |
|---|
| x |

Not a table (delimiter count mismatch):

| a | b |
|---|
| c | d |

| Inline | Content |
|---|---|
| ~~struck~~ | *em* _em_ |
| <span>raw</span> | &amp; &copy; &#x1F600; |
| ![img](https://example.org/a.png "t") | $x^2$ not math |

> | table | in quote |
> |---|---|
> | 1 | 2 |

- | table | in list |
  |---|---|
  | 1 | 2 |
