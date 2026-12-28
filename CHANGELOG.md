# Changelog

## 0.3.4 - 2026-12-28

### Added

- Add the page About with links to the documentation and the source code, and the number of stars on GitHub with a button to add yours

## 0.3.3 - 2026-12-28

### Changed

- Change the assistant to spend fewer tokens: the cache of the provider works for Claude Code and Codex, and every conversation shows its tokens

## 0.3.2 - 2026-12-28

### Added

- Add a list of models to the settings of the assistant, read from Claude Code, Codex or the API
- Add answers of the assistant that appear while they are written, a conversation that is kept after closing, and requests of several lines in the text interface
- Add pictures to requests to the assistant, and a list of conversations to open, rename and delete; a new field with a round send button

### Fixed

- Fix the manifest of a command that stayed folded when the assistant asked whether to run it

## 0.3.1 - 2026-12-26

### Changed

- Change the assistant: the output of a command takes most of the page, so that its progress can be followed
- Change steps that need root: no password dialog when sudo works without a password
- Change the assistant: the field for a request is twice as tall, and its upper edge can be dragged

### Fixed

- Fix the message when Claude Code or Codex is not installed

## 0.3.0 - 2026-12-26

### Added

- Add a GitHub token to the settings, and say when the limit of GitHub is used up and when it renews
- Add an AI assistant: Claude Code, Codex or an API looks into the cluster and proposes commands, and you decide on every change

## 0.2.1 - 2026-12-26

### Added

- Add helm, k9s and virtctl to the tools: any version, with its checksum verified

### Changed

- Change the settings: Kubernetes is chosen from published versions, and the VM image that will be used is named

## 0.2.0 - 2026-12-26

### Added

- Add a choice of the VM image: standard, patched for Longhorn and KubeVirt, or your own
- Add installing Longhorn with your own settings, separately or together with a new cluster
- Add a logo and colored icons on all buttons
- Add updating mkctl itself: it looks for a new version at the start and every hour, or when you ask

### Fixed

- Fix the images page when the cluster is not running: it says so and still lists the images of this computer

## 0.1.1 - 2026-12-25

### Added

- Add VM images with what Longhorn and KubeVirt need

### Fixed

- Fix volumes of gp3 and local path classes being lost when the cluster stops

## 0.1.0 - 2026-12-25

First release.
