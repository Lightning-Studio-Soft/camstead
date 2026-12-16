variable "domain" {
  description = "The website's domain; its Route 53 zone comes from infra/dns."
  type        = string
  default     = "mycamstead.com"
}

variable "region" {
  description = "Region for the bucket. CloudFront certificates must be in us-east-1."
  type        = string
  default     = "us-east-1"
}

variable "live" {
  description = "Point mycamstead.com and www at the site (live since 2026-10-11). False serves it only on the CloudFront address."
  type        = bool
  default     = true
}
