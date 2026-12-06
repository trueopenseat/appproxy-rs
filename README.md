# appproxy-rs

Serves containerised data applications to signed-in users, one instance per
user, from a static list of app definitions. It builds on
[containerproxy-rs](https://github.com/trueopenseat/containerproxy-rs), which
starts the containers and proxies traffic into them.

## Status

The repository exists; the crate is not here yet.

## Relationship to ShinyProxy

This project aims to read the `proxy.specs` configuration of
[ShinyProxy](https://github.com/openanalytics/shinyproxy), which is Copyright
OpenAnalytics and licensed under the Apache License, Version 2.0. No code of
that project is included.

"ShinyProxy" is a product name of OpenAnalytics and "Shiny" is a trademark of
Posit Software, PBC. This project is not affiliated with, endorsed by, or a
product of either.

## Licence

Apache-2.0. See `LICENSE` and `NOTICE`.
