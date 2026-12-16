output "zone_id" {
  description = "For the SAM deploy (HOSTED_ZONE) and certificate validation."
  value       = aws_route53_zone.main.zone_id
}

output "name_servers" {
  description = "Enter these at Squarespace (Domains → DNS → custom nameservers)."
  value       = aws_route53_zone.main.name_servers
}

output "certificate_arn" {
  description = "API_CERT and RV_CERT for the SAM deploy (validated)."
  value       = aws_acm_certificate_validation.cloud.certificate_arn
}

output "ses_identity" {
  description = "SES_DOMAIN for the SAM deploy."
  value       = aws_sesv2_email_identity.domain.email_identity
}

output "dev_certificate_arn" {
  description = "API_CERT for dev's deploy (api-dev.<domain>, validated)."
  value       = aws_acm_certificate_validation.cloud_dev.certificate_arn
}
