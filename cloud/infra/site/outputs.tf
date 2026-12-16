output "bucket" {
  description = "Where site/scripts/deploy.sh uploads dist/."
  value       = aws_s3_bucket.site.bucket
}

output "distribution_id" {
  description = "For invalidations after a deploy."
  value       = aws_cloudfront_distribution.site.id
}

output "preview_url" {
  description = "The site before the domain points at it (var.live = false)."
  value       = "https://${aws_cloudfront_distribution.site.domain_name}"
}
