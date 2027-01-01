# Plugins

Add a task list, inspect Git history or follow pull requests in Chord.

1. Open **Settings** › **Plugins**. Choose **todos** for project tasks,
   **git** for local changes and history, or **github** for pull requests.
   The GitHub plugin uses `gh`.
2. Review what the plugin adds. A plugin runs with your privileges on the
   computer that holds the project. It can read and write your files.
3. Choose **Turn on** only for a plugin you trust. This enables it across
   projects, including [remote projects](reference/plugins.md#projects-on-other-machines).

Look below the file tree for plugin sections. Plugins can also add
[commands to the palette](reference/plugins.md#palette-commands).

## Adding another source

In **Settings** › **Plugins**, choose **Add a source…**. Enter the
**Repository URL or directory** and choose **Add**. Turn on the plugins
you want from that source.

See [plugin sources](reference/plugins.md#where-plugins-come-from) for
choosing a branch, tag or commit and managing updates. To build your own
plugin, start with [Writing one](reference/plugins.md#writing-one).
