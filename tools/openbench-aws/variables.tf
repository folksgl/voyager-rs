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
  description = "Spot worker types. All the same size (no fleet overshoot into the quota), all no-SMT AMD (one vCPU per core)."
  type        = list(string)
  default     = ["c8a.12xlarge", "c7a.12xlarge"]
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
