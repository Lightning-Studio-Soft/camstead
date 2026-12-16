terraform {
  # The flake's Terraform (nixpkgs).
  required_version = "~> 1.16.4"

  required_providers {
    aws = {
      source  = "hashicorp/aws"
      version = "~> 6.68"
    }
  }

  # Bucket, key (terraform/ftps-lightsail-<env>.tfstate) and region come
  # from `make ftps-init ENV=…` (cloud/Makefile), as for infra/ftps. S3's
  # own lock file, no DynamoDB table.
  backend "s3" {
    use_lockfile = true
    encrypt      = true
  }
}
