export const dockerCopy = {
  apps:"Apps", docker:"Docker", views:"Resource views",
  storage:"Docker storage", refresh:"Refresh disk usage", checking:"Measuring Docker storage…",
  changed:"Docker engine changed. Refresh disk usage to measure the current engine.",
  diskNote:"Shared layers can overlap. These sizes are separate from the Docker virtual disk and are not additive.",
  categories:{Images:"Images",Containers:"Containers","Local Volumes":"Volumes","Build Cache":"Build cache"} as Record<string,string>,
  categoryInfo:{Images:"Image layers",Containers:"Writable layers","Local Volumes":"Local volumes","Build Cache":"Build records"} as Record<string,string>,
  stats:"Running containers", empty:"No running containers.", none:"No matching entries.",
  active:"active", reclaimable:"reclaimable",
  sample:"Collecting container metrics…", sampled:"Sampled", measured:"Measured", paused:"Monitoring paused",
  requested:"GPU requested", missing:"Unavailable",
  gpuOption:"Use local NVIDIA exporter", noExporter:"No metrics from 127.0.0.1:9835.",
  about:"About these measurements",
  scope:"CPU follows Docker stats and can exceed 100% across cores. RAM is usage against the container limit. Docker Desktop and VM overhead stay separate.",
  gpuInfo:"Docker reports GPU requests, not utilization. Enable the local NVIDIA exporter to read the busiest observed GPU process for each exact container ID from 127.0.0.1:9835/metrics. Missing values are unknown.",
  headers:["Container","CPU","RAM / limit","GPU · peak process"],
  diskHeaders:["Name","Details","Size"], size:"Size", name:"Name", cpu:"CPU", gpu:"GPU", ram:"RAM",
  search:"Find a container", find:"Filter items", previous:"Previous", next:"Next",
  unique:"unique", shared:"shared", links:"links", used:"In use", idle:"Not in use",
  details:"Loading disk items…", retry:"Retry", sort:"Sort containers by",
  errors:{
    offline:"Docker is stopped or access is denied. Check Docker Desktop and retry.",
    missing:"Docker CLI not found. Check your local Docker Desktop installation.",
    timeout:"Docker took too long to respond. Retry when the engine is ready.",
    large:"Docker returned more data than Roomit could safely display.",
    context:"Only local Docker sockets are supported. Select a local Docker context.",
    invalid:"This Docker version returned unsupported data."
  } as Record<string,string>
};
