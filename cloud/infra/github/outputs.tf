output "role_arns" {
  description = "Each environment's deploy role; tools/setup_github_repo.sh stores it as that environment's AWS_DEPLOY_ROLE_ARN secret (a secret, so the account id stays masked in public logs)."
  value       = { for env, role in aws_iam_role.deploy : env => role.arn }
  sensitive   = true
}

output "site_bucket" {
  description = "Prod's downloads go to s3://<bucket>/downloads/."
  value       = data.terraform_remote_state.site.outputs.bucket
  sensitive   = true
}

output "site_distribution_id" {
  description = "Invalidated after prod uploads downloads."
  value       = data.terraform_remote_state.site.outputs.distribution_id
  sensitive   = true
}

output "function_boundary_arns" {
  description = "Each environment's functions' permissions boundary: `make deploy ENV=<env> FUNCTION_BOUNDARY=<arn>`, once."
  value       = { for k, p in aws_iam_policy.function_boundary : k => p.arn }
}
