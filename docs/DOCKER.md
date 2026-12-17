# Local Docker measurements

Open **Live resources → Docker**. Roomit uses the installed Docker CLI and a
local Docker socket. Remote TCP and SSH contexts are unsupported. Roomit does
not start the daemon, run commands in containers, prune data or modify volumes.
These results stay in the current app session, separate from saved file scans.

## Disk usage

The first visit and **Refresh disk usage** request a Docker disk summary.
Choose a card to fetch a detailed inventory, sorted largest first. Select the
card again to collapse the list. Use the filter to find an item by name or ID.
The first expansion requests a separate snapshot. Counts can differ from the
summary when containers start or stop between requests. Refresh after changing
Docker contexts. Multiple tags for an image ID share one detail row.

- **Images** shows Docker's image total. Each row can include shared and unique layers.
- **Containers** covers writable layers, including stopped containers.
- **Volumes** covers Docker-managed local volumes. Host bind mounts are outside this measurement.
- **Build cache** shows cache records and whether each is in use.

These are Docker-reported sizes. Shared layers can appear in several places.
Do not add the cards or infer the physical size of Docker Desktop's virtual disk.
Reclaimable amounts are estimates from Docker. No cleanup action is available.

## Running containers

Roomit requests a new Docker stats sample about every three seconds while
this tab is visible. Slow requests finish before another sample starts. Pause
monitoring or switch views to stop polling. The timestamp identifies the
latest sample. Filter by container name or ID and sort by RAM, CPU, GPU or name.

CPU uses Docker's scale and can exceed 100% for multi-core workloads. The
CPU bar fills at 100%. RAM shows usage and the container limit reported by
Docker. Docker Desktop host processes remain in **Apps**. Host readings and
container statistics can cover the same work.

**GPU requested** means a container requested GPU capabilities. It does not
establish usage. Docker stats alone supplies no per-container GPU percentage.
If you already run a local NVIDIA GPU exporter with per-process SM utilization
and workload identity, enable **Use local NVIDIA exporter**. This optional
setting reads only `http://127.0.0.1:9835/metrics`, without proxy or redirects.
Roomit does not install an exporter or send container identifiers to it.

Roomit matches the full 64-character `container_id` label on
`nvidia_smi_compute_app_sm_utilization_ratio` or
`nvidia_smi_graphics_app_sm_utilization_ratio`. The GPU value is the
highest valid process reading for that container. It is not a sum across
processes, VRAM usage or device-wide utilization. Missing labels, unsupported
driver features or missing samples leave the percentage unavailable.

## Local validation

Run `cargo test -p roomit --lib docker::` for offline checks.
With a running local Docker engine, use
`cargo test -p roomit --lib docker::tests::verify_local_engine -- --ignored --nocapture`
to check the CLI integration. The test prints aggregate sizes and counts only.
Check the UI against `docker system df` and `docker stats --no-stream` close
together in time. Test a stopped engine, an empty list, a GPU request without
telemetry, pause/resume and the return to **Apps**.
