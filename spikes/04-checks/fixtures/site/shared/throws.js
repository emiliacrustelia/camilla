window.__fixtureScriptRan = true;
const list = document.querySelector(".missing-list");
list.appendChild(document.createElement("li")); // TypeError: list is null
