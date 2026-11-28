variable "region" {
  description = "Where everything runs. us-east-2 had the cheapest no-SMT AMD Spot cores on 2026-11-28."
  type        = string
  default     = "us-east-2"
}

variable "budget_email" {
  description = "Who the monthly budget alerts go to."
  type        = string
}

variable "budget_usd" {
  description = "Monthly budget for everything tagged project=voyager-ob."
  type        = number
  default     = 30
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
    Spot worker types: c8a only. OpenBench scales the time control by each machine's bench speed,
    so a slower core plays longer games: c7a (Zen 4, 2.07M nps under load against c8a's 2.77M,
    measured 2026-11-28) cost about 1.9x as much per game. The 8xlarge is a fallback for when
    12xlarge Spot capacity is short; no mix of these can exceed max_workers x 48 vCPUs.
  EOT
  type        = list(string)
  default     = ["c8a.12xlarge", "c8a.8xlarge"]
}

variable "max_workers" {
  description = "Workers while a test is active. 5 x 48 vCPUs = 240, inside the 256-vCPU Spot quota."
  type        = number
  default     = 5
}

variable "idle_minutes" {
  description = "The server stops itself after this long with no active test and no web UI use."
  type        = number
  default     = 120
}
