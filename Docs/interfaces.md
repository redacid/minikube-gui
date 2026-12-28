# Window, text interface, commands

`mkctl` has three interfaces with the same abilities. All of them use the same settings and do the same work, so you can
change between them at any time.

| | Start it with | Good for |
|---|---|---|
| Window | `mkctl gui`, or the menu of applications | everyday work |
| Text interface | `mkctl tui` | a server over SSH, or if you like the keyboard |
| Command line | `mkctl COMMAND` | scripts and single steps |

## What happens before an action runs

Actions that change parts of the cluster or of your computer first read the current state and show:

- the **steps**, in order, with the names, addresses and files they affect;
- **warnings**, such as "The network may drop for a few seconds";
- the **settings** the action uses. Change one and the steps follow.

![Set up DNS: the steps, the warnings and the domains](images/dns.png)

Nothing runs until you press the button with the name of the action (`y` in the text interface). Settings you changed there
are saved at that moment. **Cancel** (`Esc`) leaves everything as it was.

Destroying the cluster, deleting a node and deleting images ask a question instead. Deploy, Start and Stop begin at once.

One action runs at a time. Its output appears at the bottom of the window as it is written.

## Window

![The cluster page](images/cluster.png)

| Page | What is there |
|---|---|
| **Cluster** | All actions on the left. State, load, workloads, ingresses and volume claims on the right, updated by themselves |
| **Nodes** | Every node with its load; adding and deleting nodes |
| **Images** | Images in the cluster and in the Docker of this computer |
| **Tools** | Versions of [`kubectl`, `minikube`, `helm`, `k9s` and `virtctl`](tools.md), and of `mkctl` |
| **Assistant** | [An AI assistant](assistant.md) that looks into the cluster and changes it when you agree |
| **Settings** | All settings in tabs, with **Save**, **Revert** and **Load defaults** |
| **About** | What `mkctl` is, its version, and links to the documentation and the source code |

The dot at the bottom left shows whether the cluster is running. **Star on GitHub** above it shows how many
stars `mkctl` has, and opens its page, where you can add yours.

Select text with the mouse and copy it with `Ctrl+C`. **Copy** above the output copies all of it.

`mkctl gui --settings`, `--images`, `--nodes`, `--tools`, `--assistant` and `--about` open the window on that page.

## Text interface

![The text interface](images/tui.png)

The last line always shows the keys that work now. `j` and `k` move like the arrows, except where you type.

### Main page

| Key | What it does |
|---|---|
| `↑` `↓`, `Enter` | Choose an action and run it |
| `Tab` | Settings |
| `n`, `i`, `t`, `a` | Nodes, images, tools, [assistant](assistant.md) |
| `b` | About `mkctl`: `d` opens the documentation, `s` the source code, where you can give it a star |
| `o` | Switch between details of the cluster and the output |
| `u` | Check for a new version of `mkctl`, install it, and restart |
| `PgUp` `PgDn` | Scroll |
| `q`, `Esc` | Quit. Does nothing while an action is running |

### Before an action

| Key | What it does |
|---|---|
| `y` | Apply |
| `Esc` | Cancel |
| `↑` `↓`, `Enter`, `←` `→` `Space` | Choose and change a setting |
| `r` | Undo the changes to these settings |
| `b` | Backup on or off, when growing the disk |
| `PgUp` `PgDn` | Scroll the steps |

### Settings

| Key | What it does |
|---|---|
| `PgUp` `PgDn` | Previous and next tab |
| `Enter` | Edit. Items of a list are separated by `;` |
| `←` `→` `Space` | Change a switch or a choice |
| `s` | Save |
| `r`, `d` | Undo unsaved changes; load the defaults |
| `Tab`, `Esc` | Back. Unsaved changes stay until you quit |

In the list of addons `Space` ticks and `Enter` finishes. In the storage classes `Space` ticks, `Enter` edits, `a` adds one
from a template, `d` removes one from the settings and `Esc` finishes.

### Nodes

| Key | What it does |
|---|---|
| `a` | Add a worker: type its CPUs and memory in MB, such as `4 4096` |
| `c` | Add a control plane, in a highly available cluster |
| `d` | Delete the chosen node |

### Images

| Key | What it does |
|---|---|
| `Space` | Tick an image |
| `u` | Tick all unused ones in the cluster |
| `d` | Delete the ticked ones from the cluster |
| `l` | Copy the ticked ones from the local Docker into the cluster |
| `p`, `a` | Pull by name; load an archive |
| `r` | Read the lists again |

### Tools

Type the beginning of a version to filter the list, `Enter` installs the chosen one. `Tab` goes to the next program.

### Assistant

Type a request, `Enter` sends it. `Alt+Enter` or `Ctrl+J` starts a new line, arrows, `Home` and `End` move the cursor, and a
pasted text keeps its lines. `y` runs the command it shows, `n` does not. `s` stops the work, `F2` starts a new
conversation, `F3` opens the list of them: `Enter` goes on with one, `r` renames, `d` deletes. `F4` adds a picture by its path, an
empty path removes the last one. `Esc` goes back while the work goes on.

## Command line

[Commands](commands.md) lists all of them. The rules they share:

- In a terminal, an action that has steps to show prints them and asks before it starts. `-y` skips the question.
- Without a terminal, such as in a script or CI, commands that can lose something stop with an error unless they have
  `-y`: `destroy`, `node remove`, `image remove`, `image prune`, `addons`, `storage`, `disk-extend`. The others run.
- The exit code is `0` on success and `1` on an error. Errors go to stderr.
- `-c FILE` uses another settings file, which is also how you [run several clusters](cluster.md#several-clusters).

```sh
mkctl -y -c ci.toml addons
```

## Passwords

`mkctl` does not run as root. A few steps need it: host DNS, growing the disk, and installing programs into a system folder.
Those ask for your password through `sudo` in a terminal, and through a system dialog in the window and the text interface.
Each of them asks once. If `sudo` works for you without a password, nothing asks. On a server without that dialog, run these steps as commands.
