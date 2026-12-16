terraform {
  # The flake's Terraform (nixpkgs).
  required_version = "~> 1.16.4"

  required_providers {
    aws = {
      source  = "hashicorp/aws"
      version = "~> 6.68"
    }
  }

  # Bucket, key and region come from `make site-init` (cloud/Makefile), as for
  # infra/dns. S3's own lock file, no DynamoDB table.
  backend "s3" {
    use_lockfile = true
    encrypt      = true
  }
}
