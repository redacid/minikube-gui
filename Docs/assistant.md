# Assistant

Say in your own words what you need. The assistant looks into the cluster, finds problems, installs applications, creates
resources, manages the cluster and changes the settings of `mkctl`. You see every change before it is made.

![The assistant shows a manifest and asks](images/assistant.png)

It is on the page **Assistant** of the window, under the key `a` in the text interface, and in the terminal:

```sh
mkctl ask                                             # a conversation
mkctl ask "Why does the pod web not start?"           # one request
mkctl ask --continue                                  # go on with the conversation of the window
```

In the window, `Enter` sends the request and `Shift+Enter` starts a new line. Drag the line above the field to make it taller.
In the text interface a new line is `Alt+Enter` or `Ctrl+J`, and the field grows with the text.

The answer appears while the model writes it. Codex gives it only when it is complete.

More examples:

- Install PostgreSQL with a 5 GB volume into the namespace shop
- Install the chart podinfo with helm, two replicas
- Give new clusters 24 GB of memory and switch on the dashboard
- Which pods use the most memory?

## Choose a model

In the settings, on the tab [Assistant](settings.md#assistant):

| Who answers | What it needs |
|---|---|
| `claude` | [Claude Code](https://code.claude.com/docs) installed and signed in. This is the default |
| `codex` | [Codex](https://developers.openai.com/codex) installed and signed in |
| `anthropic` | A key of the Anthropic API |
| `openai` | The address of an API compatible with OpenAI, the name of a model, and a key if the server wants one. Works with Ollama, LM Studio and others on your computer |

`mkctl` asks the chosen provider which models it has: Claude Code and Codex on this computer, or the API at the address in the
settings. In the window press **Choose** next to **Model**, in the text interface `Enter` on it; `mkctl ask --models` prints the
list. A name that is not in the list can be typed. Another provider clears the model.

After you changed the provider, the address or the key of an API, press **Read the list**: it sends the key to that address.
Asking for the list uses no model and costs nothing.

Claude Code and Codex use your subscription or account there, the APIs bill your key. A small local model may not manage the
form of the answers.

## What it may do

The model runs nothing itself. It proposes commands, and `mkctl` checks them:

| Command | What happens |
|---|---|
| Reads the cluster, such as `kubectl get`, `kubectl logs`, `helm list`, `mkctl status` | Runs at once |
| Everything else, and everything that reads Secrets or files | Waits for you: **Run** or **Do not run**. You see the full command and manifest. What deletes something is red |
| Another cluster, another user, the keys in the settings, commands that need a terminal | Never runs |

After **Do not run** the rest of the plan is dropped, and you can say what you want instead. **Stop** ends the work at once; a
command that was running may have done a part of it.

Read a command before you run it: a model can be wrong. Text in the cluster, such as a log, can try to give it orders. It is
told to ignore them, and no change happens without you.

## What leaves your computer

The provider you chose gets what you write, the names of the settings and what the commands print, up to 12000 characters of
each. That can be logs, environment variables of pods and `mkctl config`. The GitHub token and the key of the API are never in it.
If nothing may leave your computer, use `openai` with a local server.

## The conversation is kept

You can close `mkctl` and go on later: the window and the text interface open with the last conversation, every settings file with
its own. A command that waited for your answer is not run. `mkctl ask` keeps nothing, unless you add `--continue`.

It is in `~/.local/state/mkctl`, in a file only you can read, with what the commands printed. Passwords
that `mkctl` recognizes are left out: Secrets, values of helm, settings named like a password. What you typed yourself or what
stands in a log is kept. **New conversation** (`F2` in the
text interface) deletes it. After you choose another provider, that one gets the whole conversation with your next request, so start
a new one if it should not.
