variable "region" {
  description = "Where the SPRT instances run. us-east-2 had the cheapest c8a Spot cores on 2026-11-28."
  type        = string
  default     = "us-east-2"
}

variable "budget_email" {
  description = "Who the monthly budget alerts go to."
  type        = string
}

variable "budget_usd" {
  description = "Monthly budget for everything tagged project=voyager-sprt."
  type        = number
  default     = 30
}
