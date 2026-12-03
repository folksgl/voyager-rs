variable "region" {
  description = <<-EOT
    Where everything runs. us-east-2 had the cheapest no-SMT AMD Spot cores on 2026-11-28
    (`ob prices`). Changing it rebuilds the whole stack, server and database included (README.md,
    Choosing the region and zones).
  EOT
  type        = string
  default     = "us-east-2"
}

variable "worker_azs" {
  description = <<-EOT
    The zones Spot workers may launch in: a subset of the region's first three, which are the
    only ones with subnets. All three by default: more pools mean more capacity and fewer
    interruptions, and the allocation strategy weighs each pool's price. Zone names map to
    physical zones per account, and `ob prices` reports this account's names.
  EOT
  type        = list(string)
  default     = ["us-east-2a", "us-east-2b", "us-east-2c"]
  validation {
    condition     = length(var.worker_azs) > 0
    error_message = "worker_azs needs at least one zone."
  }
}

variable "budget_email" {
  description = "Who the monthly budget alerts go to."
  type        = string
}

variable "budget_usd" {
  description = "Monthly budget alarm for everything tagged project=voyager-ob: $X, the scaler's monthly cap under the $X total budget (docs/roadmap.md, section 6). It only sends email; openbench/scaler.json's caps stop the fleet."
  type        = number
  default     = 400
}

variable "openbench_ref" {
  description = "The upstream OpenBench commit the server runs and the clients download (pinned; D-41)."
  type        = string
  default     = "8b5367399533eaa3f697d6b39bf8b5cd6a9c3a5c"
}

variable "server_type" {
  description = "The OpenBench server. It only serves pages and collects results."
  type        = string
  default     = "t4g.small"
}

variable "worker_types" {
  description = <<-EOT
    Spot worker types: Zen 5 (EPYC 9R45) only, one vCPU per core. OpenBench scales the time control
    by each machine's bench speed, so a slower core plays longer games: c7a (Zen 4) cost about 1.9x as
    much per game (2026-11-28). Capacity comes from the number of types and zones. The sizes are 32 and
    64 vCPUs, so they add up to 288 and an 8xlarge fits any gap. With 12xlarge and 24xlarge too, the
    group stuck at 272 and overshot the 300-vCPU quota: 14 launches refused in 25 minutes, and 5
    minutes to replace one evicted worker (2026-12-03). Sizes must be Nxlarge: main.tf weighs each type
    by its vCPUs.
  EOT
  type        = list(string)
  default     = ["c8a.8xlarge", "c8a.16xlarge", "m8a.8xlarge", "m8a.16xlarge"]
  validation {
    condition     = alltrue([for t in var.worker_types : can(regex("^[a-z0-9-]+\\.[0-9]+xlarge$", t))])
    error_message = "Every worker type must be an Nxlarge size."
  }
}

variable "worker_image" {
  description = "The workers' machine image, built by `ob image`. Empty means stock Amazon Linux, where each worker installs everything at boot: about 30 s slower, and the way back if an image is bad."
  type        = string
  default     = ""
}

variable "max_vcpus" {
  description = "The worker group's maximum size in vCPUs, inside the 300-vCPU Spot quota approved on 2026-11-29. The scaler's working size is openbench/scaler.json's target_vcpus."
  type        = number
  default     = 288
}

variable "idle_minutes" {
  description = "The server stops itself after this long with no active test and no web UI use."
  type        = number
  default     = 120
}
