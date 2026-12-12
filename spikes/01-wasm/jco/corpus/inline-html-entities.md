# Inline HTML, entities, escapes, links

<div class="x">
*not emphasis in HTML block*
</div>

<!-- comment with -- inside -->

<script>alert("raw script block passes through")</script>

Entities: &amp; &lt; &gt; &quot; &#39; &#0; &#xD800; &#1114112; &nosuchentity; &AMP &copy &ThickSpace; &#x1F980;

Escapes: \* \_ \` \# \[ \] \\ \< \& \~ \| \$

Autolinks: <https://example.org/a?b=c&d=e> <mailto:a@example.org> <a@example.org> www.example.org https://example.org

Links: [ref][Ref], [collapsed][], [shortcut], [ünïcode ref][ÜNÏCODE REF], [nested [brackets]](https://example.org/(paren)), ![alt *em*](img.png)

[ref]: https://example.org/ref "Title"
[collapsed]: <https://example.org/with space> 'single'
[shortcut]: https://example.org/s (paren title)
[ünïcode ref]: https://example.org/u

Code spans: `` ` `` ``` `` ``` `a  b` `  ` ` x `

Hard break\
backslash, and soft
break.

***bold italic*** *__mixed__* _a_b_ *a*b* **a**b** ___ * * * - - -

Setext
======

Also setext
-----------

#Not a heading ####### seven hashes # trailing #####
