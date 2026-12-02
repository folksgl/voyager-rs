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
    only ones with subnets. Zone names map to physical zones per account, and `ob prices` reports
    this account's names. On 2026-11-28 us-east-2b's c8a.12xlarge cost about $0.0106 per
    vCPU-hour over 7 days, against $0.0151 in us-east-2a and $0.0167 in us-east-2c. Adding a zone
    trades price for capacity: if 2b runs short, a test gets fewer than max_workers workers.
  EOT
  type        = list(string)
  default     = ["us-east-2b"]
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
    Spot worker types: Zen 5 (EPYC 9R45) only. OpenBench scales the time control by each machine's
    bench speed, so a slower core plays longer games: c7a (Zen 4, 2.07M nps under load against
    c8a's 2.77M, measured 2026-11-28) cost about 1.9x as much per game. m8a has c8a's cores; its
    8xlarge is the cheapest pool after c8a.12xlarge in us-east-2b (2026-12-02). The 8xlarges are
    fallbacks for when 12xlarge Spot capacity is short; no mix of these can exceed
    max_workers x 48 vCPUs. Add each type to openbench/scaler.json's vcpus too.
  EOT
  type        = list(string)
  default     = ["c8a.12xlarge", "m8a.8xlarge", "c8a.8xlarge"]
}

variable "max_workers" {
  description = "The worker group's maximum size. 6 x 48 vCPUs = 288, inside the 300-vCPU Spot quota approved on 2026-11-29. The scaler's working count is openbench/scaler.json's workers."
  type        = number
  default     = 6
}

variable "idle_minutes" {
  description = "The server stops itself after this long with no active test and no web UI use."
  type        = number
  default     = 120
}
