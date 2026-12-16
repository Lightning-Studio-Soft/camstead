# One certificate for the cloud's two hostnames (the API Gateway custom
# domains in template.yaml: ApiCertificateArn and RendezvousCertificateArn),
# validated through this zone.
resource "aws_acm_certificate" "cloud" {
  domain_name               = "api.${var.domain}"
  subject_alternative_names = ["rendezvous.${var.domain}"]
  validation_method         = "DNS"

  lifecycle {
    create_before_destroy = true
  }
}

resource "aws_route53_record" "cloud_validation" {
  for_each = {
    for o in aws_acm_certificate.cloud.domain_validation_options : o.domain_name => {
      name   = o.resource_record_name
      type   = o.resource_record_type
      record = o.resource_record_value
    }
  }

  zone_id         = aws_route53_zone.main.zone_id
  name            = each.value.name
  type            = each.value.type
  records         = [each.value.record]
  ttl             = 300
  allow_overwrite = true
}

resource "aws_acm_certificate_validation" "cloud" {
  certificate_arn         = aws_acm_certificate.cloud.arn
  validation_record_fqdns = [for r in aws_route53_record.cloud_validation : r.fqdn]
}

# Dev's API (api-dev.<domain>): a certificate of its own, so prod's never
# changes with it. The browser sign-in (ADR 0111) needs dev on this domain:
# Apple's return URL and Google's JavaScript origin are on it.
resource "aws_acm_certificate" "cloud_dev" {
  domain_name       = "api-dev.${var.domain}"
  validation_method = "DNS"

  lifecycle {
    create_before_destroy = true
  }
}

resource "aws_route53_record" "cloud_dev_validation" {
  for_each = {
    for o in aws_acm_certificate.cloud_dev.domain_validation_options : o.domain_name => {
      name   = o.resource_record_name
      type   = o.resource_record_type
      record = o.resource_record_value
    }
  }

  zone_id         = aws_route53_zone.main.zone_id
  name            = each.value.name
  type            = each.value.type
  records         = [each.value.record]
  ttl             = 300
  allow_overwrite = true
}

resource "aws_acm_certificate_validation" "cloud_dev" {
  certificate_arn         = aws_acm_certificate.cloud_dev.arn
  validation_record_fqdns = [for r in aws_route53_record.cloud_dev_validation : r.fqdn]
}
