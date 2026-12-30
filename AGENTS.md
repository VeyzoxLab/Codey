# Codey

For repository navigation, use the local Graphify index in `graphify-out/graph.json` when available.
Start with `graphify explain <symbol>` or `graphify query "<topic>"`, then verify the relevant source.
Run `npm run graph` after structural changes if the Graphify CLI is installed.
Use direct file searches for unsupported languages, including Blood and Rattle.
Keep generated indexes, local profiles, and deployment configuration out of commits.

## Build variants

Use Community for development builds and testing. Run tests with an isolated `CODEY_HOME` such as a temporary test directory or `.codey-home/community`. Directly launched executables otherwise share the user's Codey data folder.
Reserve Official for the user's daily use and releases. Keep routine test builds and installs separate from the user's Official installation and release artifacts.
