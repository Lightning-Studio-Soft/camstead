variable "region" {
  description = "Region of the cloud stacks."
  type        = string
  default     = "us-east-1"
}

variable "domain" {
  description = "The product's Route 53 zone (infra/dns)."
  type        = string
  default     = "mycamstead.com"
}

variable "oidc_subject_prefix" {
  description = <<-EOT
    The repository's OIDC subject prefix. GitHub's immutable subjects carry
    the owner's and the repository's numeric ids, so a renamed or recreated
    repository can't take over the roles. Read it with
    `gh api repos/<owner>/<repo>/actions/oidc/customization/sub`.
  EOT
  type        = string
  default     = "repo:Lightning-Studio-Soft@342530509/camstead@1499322135"
}

variable "inbound_rule_set" {
  description = "The account's active SES receipt rule set, where prod adds its support@ forwarding rule. `make github-plan` reads it from SES."
  type        = string
}

variable "environments" {
  description = "One deploy role per GitHub environment, and the custom domains its stack serves."
  type = map(object({
    api_domains   = list(string)
    record_names  = list(string)
    record_types  = list(string)
    downloads     = bool
    inbound_mail  = bool
    e2e_parameter = bool
    # Parameters outside /camstead/<env>/ its functions read (Cloud AI's key).
    shared_parameters = list(string)
  }))
  default = {
    dev = {
      api_domains   = ["api-dev.mycamstead.com", "rendezvous-dev.mycamstead.com"]
      record_names  = ["api-dev.mycamstead.com", "rendezvous-dev.mycamstead.com"]
      record_types  = ["A", "AAAA"]
      downloads     = false
      inbound_mail  = false
      e2e_parameter = true

      shared_parameters = []
    }
    prod = {
      api_domains   = ["api.mycamstead.com", "rendezvous.mycamstead.com"]
      record_names  = ["api.mycamstead.com", "rendezvous.mycamstead.com", "mycamstead.com"]
      record_types  = ["A", "AAAA", "MX"]
      downloads     = true
      inbound_mail  = true
      e2e_parameter = false

      shared_parameters = []
    }
  }
}
