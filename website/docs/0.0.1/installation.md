---
title: Installation
description: Install the CLI with curl, or add the npm package to a project.
---
<!-- fixme: placeholder copy -->

testingterm runs on macOS and Linux, on both arm64 and x64. Windows is not supported yet.

## Install the CLI

```sh
$ curl -fsSL https://testingterm.com/install | sh
```

The installer always installs the latest release. It downloads its own Node runtime and the engine into `~/.local/share/testingterm`, puts a `testingterm` command in `~/.local/bin`, and offers to install the agent skill.

## Add it to a project

To stay on this version, pin it:

```sh
$ npm install --save-dev testingterm@0.0.1
```

The package contains the library, its types, the `testingterm` command, and the engine for your platform. Requires Node 22.15 or later.

## Install the agent skill

```sh
$ testingterm setup
```
