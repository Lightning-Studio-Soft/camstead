variable "domain" {
  description = "The Camstead cloud's domain (registered at Squarespace)."
  type        = string
  default     = "mycamstead.com"
}

variable "region" {
  description = "Region for the provider; Route 53 itself is global."
  type        = string
  default     = "us-east-1"
}
