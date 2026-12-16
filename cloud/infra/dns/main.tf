# DNS for mycamstead.com. The domain's nameservers point at this zone. The
# SAM stacks add their own records here (template.yaml, HostedZoneId).

provider "aws" {
  region = var.region

  default_tags {
    tags = {
      Project   = "camstead"
      ManagedBy = "terraform"
      Module    = "cloud/infra/dns"
    }
  }
}

resource "aws_route53_zone" "main" {
  name    = var.domain
  comment = "Camstead cloud (registered at Squarespace)"

  lifecycle {
    # Deleting the zone takes the domain offline until Squarespace points at
    # a new one.
    prevent_destroy = true
  }
}
