// Presses the buttons of the launcher's window for tools/update_trial.ps1, as a player would, through the debugging port
// of its web view. The launcher knows nothing of this: WebView2 opens the port when a policy of the machine says so.
//
//   node update_trial_window.mjs <port> find "Check Updates" 60       looks for a card of a tool, wherever its page is
//   node update_trial_window.mjs <port> tool "Check Updates"          presses a card of a tool, wherever its page is
//   node update_trial_window.mjs <port> answer "<text>" "<button>" 60  waits for a question with this text and answers it
//   node update_trial_window.mjs <port> quiet 15                      no question may come in this time, and the window has to be there
//   node update_trial_window.mjs <port> sees "<text>" 30              waits until the window shows this text
//   node update_trial_window.mjs <port> state                         what is open now
const [port, command, ...words] = process.argv.slice(2);
const pause = (milliseconds) => new Promise((resolve) => setTimeout(resolve, milliseconds));

/** Runs a function in one window and gives back what it returns. */
function run(page, work, ...given) {
  return new Promise((resolve, reject) => {
    const socket = new WebSocket(page.webSocketDebuggerUrl);
    const late = setTimeout(() => (socket.close(), reject(new Error("the window does not answer"))), 10_000);
    socket.onerror = () => reject(new Error("the window is gone"));
    socket.onopen = () => {
      const expression = `(${work})(...${JSON.stringify(given)})`;
      socket.send(JSON.stringify({ id: 1, method: "Runtime.evaluate", params: { expression, returnByValue: true, awaitPromise: true } }));
    };
    socket.onmessage = ({ data }) => {
      const { id, result, error } = JSON.parse(data);
      if (id !== 1) return;
      clearTimeout(late);
      socket.close();
      if (error || result.exceptionDetails) reject(new Error(error?.message ?? result.exceptionDetails.exception?.description ?? "it failed there"));
      else resolve(result.result.value);
    };
  });
}

/** Every window of the launcher: for a moment there are two, the old one and the updated one. */
async function windows() {
  try {
    const list = await (await fetch(`http://127.0.0.1:${port}/json/list`)).json();
    return list.filter(({ type, webSocketDebuggerUrl }) => type === "page" && webSocketDebuggerUrl);
  } catch {
    return [];
  }
}

/** The questions that are open in a window, the top one last. */
const questions = (page) =>
  run(page, () =>
    [...document.querySelectorAll("dialog[open]")].map((dialog) => ({
      text: dialog.querySelector(".dialog-body")?.innerText ?? "",
      buttons: [...dialog.querySelectorAll(".dialog-foot button")].map((button) => button.innerText.trim()),
    })),
  );

async function open() {
  const all = [];
  for (const page of await windows()) {
    // One that closes at this moment has nothing to say.
    for (const question of await questions(page).catch(() => [])) all.push({ page, ...question });
  }
  return all;
}

const plain = (text) => text.replace(/\s+/g, " ").trim();
const said = (all) => all.map(({ text, buttons }) => `[${plain(text)}] (${buttons.join(" | ")})`).join("\n") || "no question";

/** Tries until `look` gives something back. */
async function until(seconds, look, failure) {
  const end = Date.now() + seconds * 1000;
  for (;;) {
    const found = await look();
    if (found) return found;
    if (Date.now() > end) throw new Error(await failure());
    await pause(250);
  }
}

/** Looks for a tool in every page of the launcher, and presses it if asked to. */
async function card(name, seconds, presses) {
    const look = async (wanted, presses) => {
      const card = () => [...document.querySelectorAll(".card.tool")].find((card) => card.querySelector(".tool-name")?.innerText.trim() === wanted);
      for (const item of [null, ...document.querySelectorAll(".nav-item[data-page]")]) {
        item?.click();
        await new Promise((resolve) => setTimeout(resolve, 300));
        const found = card();
        // Another job can still be running.
        if (found && !presses) return true;
        if (found) return found.getAttribute("aria-disabled") !== "true" && (found.click(), true);
      }
      return false;
    };
    await until(
      Number(seconds),
      async () => {
        for (const page of await windows()) if (await run(page, look, name, presses).catch(() => false)) return true;
      },
      async () => `there is no ${name} to press; ${said(await open())}`,
    );
}

const commands = {
  find: (name, seconds = 60) => card(name, seconds, false),
  tool: (name, seconds = 60) => card(name, seconds, true),

  async answer(text, button, seconds = 60) {
    let other = 0;
    const { page } = await until(
      Number(seconds),
      async () => {
        const all = await open();
        const found = all.find((question) => plain(question.text).includes(plain(text)));
        if (found) return found;
        // A question that nobody expects does not go away by waiting.
        other = all.length ? other + 1 : 0;
        if (other > 20) throw new Error(`another question than "${text}" is open: ${said(all)}`);
      },
      async () => `the question "${text}" did not come; ${said(await open())}`,
    );
    const press = (text, button) => {
      const same = (dialog) => (dialog.querySelector(".dialog-body")?.innerText ?? "").replace(/\s+/g, " ").includes(text);
      const dialog = [...document.querySelectorAll("dialog[open]")].find(same);
      const found = [...(dialog?.querySelectorAll(".dialog-foot button") ?? [])].find((element) => element.innerText.trim() === button);
      found?.click();
      return !!found;
    };
    if (!(await run(page, press, plain(text), button))) throw new Error(`there is no button "${button}"; ${said(await open())}`);
  },

  async quiet(seconds, wait = 60) {
    // An empty page and one that hangs ask nothing either.
    const shows = async () => {
      for (const page of await windows()) if (await run(page, () => !!document.querySelector(".nav-item[data-page]")).catch(() => false)) return true;
    };
    await until(Number(wait), shows, () => "the window does not answer or shows no page of the launcher");
    const end = Date.now() + Number(seconds) * 1000;
    while (Date.now() < end) {
      const all = await open();
      if (all.length) throw new Error(`a question came: ${said(all)}`);
      await pause(250);
    }
    if (!(await shows())) throw new Error("the window does not answer any more");
  },

  async sees(text, seconds = 60) {
    const has = (wanted) => document.body.innerText.replace(/\s+/g, " ").includes(wanted);
    await until(
      Number(seconds),
      async () => {
        for (const page of await windows()) if (await run(page, has, plain(text)).catch(() => false)) return true;
      },
      async () => `the window does not show "${text}"; ${said(await open())}`,
    );
  },

  async state() {
    const version = await fetch(`http://127.0.0.1:${port}/json/version`)
      .then((answer) => answer.json())
      .then((about) => about.Browser)
      .catch((error) => `nobody answers at port ${port} (${error.cause?.code ?? error.message})`);
    const all = await windows();
    console.log(`${version}; ${all.length} windows; ${said(await open())}`);
    const about = () => {
      const pages = [...document.querySelectorAll(".nav-item[data-page]")].map((item) => item.dataset.page + (item.getAttribute("aria-current") ? "*" : ""));
      return [`${location.href} ${innerWidth}x${innerHeight} ${navigator.language}, ${document.readyState}`, `pages: ${pages.join(" ") || "none"}`, `text: ${document.body.innerText}`];
    };
    for (const page of all) {
      const lines = await run(page, about).catch((error) => [page.url, error.message]);
      for (const line of lines) console.log(`  ${plain(line).slice(0, 1500)}`);
    }
  },
};

if (!commands[command]) throw new Error(`unknown command ${command}`);
await commands[command](...words).catch((error) => {
  console.error(error.message);
  process.exitCode = 1;
});
