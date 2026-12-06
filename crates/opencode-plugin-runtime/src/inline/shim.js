// The entry the runtime writes for an inline script, never the script's author
// (docs/larry/VIZ.md §3-§4).
//
// It counts what the script draws through `@rune/ui` against the budget, then renders the reply's
// own module. That module is `./inline.js`, so every stack frame it reports names the fence line
// its author wrote.
const ui = require("@rune/ui");
for (const name of Object.getOwnPropertyNames(ui)) {
  const build = ui[name];
  if (typeof build !== "function") continue;
  ui[name] = function (...args) {
    __inlineCount(name);
    return build.apply(this, args);
  };
}

const script = require("./inline.js");
if (!script || typeof script.render !== "function") {
  throw new Error("an inline script exports { render(view) }");
}

module.exports = {
  render(view) {
    __inlineReset();
    return script.render(view);
  },
};
