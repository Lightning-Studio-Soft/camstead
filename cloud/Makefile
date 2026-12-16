# Camstead cloud (accounts, rendezvous, push relay). See cloud/AGENTS.md.
#
#   make check              fmt --check, clippy -D warnings, unit tests
#   make deny               cargo deny check licenses (deny.toml: AGPL-3.0 cloud, no other copyleft)
#   make ddb-local          DynamoDB Local on :8000 (idempotent)
#   make test-integration   tests that need DynamoDB Local
#   make local              camstead-cloud on :8787 (all routes + fakes)
#   make e2e                e2e crate against a fresh local server
#   make e2e ENV=dev        e2e against deployed dev
#   make build              static arm64 (musl) Lambda zips in target/lambda/<fn>/bootstrap.zip
#   make deploy ENV=dev     package + deploy camstead-cloud-dev (owner, or an agent under AGENTS.md rule 9; prod needs CONFIRM_PROD=yes)
#   make ssm-init ENV=dev   create missing SSM secrets (owner, or an agent under rule 9)
#   make outputs ENV=dev
#   make dns-plan           Terraform plan for the mycamstead.com zone (infra/dns); make dns-apply applies it (owner, or rule 9)
#   make dns-outputs        the zone id and the nameservers to enter at Squarespace
#   make site-plan          Terraform plan for the website's S3 + CloudFront (infra/site; live on mycamstead.com); make site-apply
#   make github-plan        Terraform plan for GitHub Actions' deploy roles (infra/github: OIDC, dev and prod); make github-apply
#   make ftps-ssm ENV=dev   the FTPS ingest's token: private/aws/ftps/<env>.json and SSM /camstead/<env>/ftps (never overwritten)
#   make ftps-plan ENV=dev  Terraform plan for the FTPS ingest's host (dev: infra/ftps, EC2; prod: infra/ftps-lightsail; ADR 0034); make ftps-apply applies it
#   make ftps-deploy ENV=dev  build camstead-ftps and install it on that host; make ftps-run ENV=dev CMD='…' runs a command there
#   make ftps-start ENV=dev   dev's FTPS host runs on demand: start it (it stops itself when idle); ftps-stop, ftps-status

SHELL := /usr/bin/env bash
ROOT := $(abspath .)
ENV ?= dev
AWS_PROFILE ?=
AWS_ENV := $(if $(AWS_PROFILE),AWS_PROFILE=$(AWS_PROFILE))
REGION ?= us-east-1
# Cloud AI's Claude API key, the SSM parameter's full name (ADR 0116). Dev's
# holds no key, so Cloud AI stays off there. Always passed, so a stack never
# keeps an old value; `deploy` checks it exists where Cloud AI is on.
ANTHROPIC_KEY_PARAM ?= /camstead/$(ENV)/anthropic/api_key
STACK := camstead-cloud-$(ENV)
ARTIFACT_BUCKET ?= camstead-artifacts-$(shell $(AWS_ENV) aws sts get-caller-identity --query Account --output text 2>/dev/null)-$(REGION)
FUNCTIONS := auth-api relay-api homes-api relay-meter recording-sweep rendezvous-ws mail-forwarder commerce-api ai-summary
DDB_PORT ?= 8000
LOCAL_PORT ?= 8787
TOOLS := source $(ROOT)/tools/env.sh &&

.DEFAULT_GOAL := help
.PHONY: help check deny fmt lint test ddb-local ddb-stop test-integration local e2e build validate deploy ssm-init outputs clean artifact-bucket dns-init dns-plan dns-apply dns-outputs site-init site-plan site-apply site-outputs github-init github-plan github-check github-apply github-outputs ftps-ssm ftps-ssh-key ftps-init ftps-plan ftps-apply ftps-outputs ftps-build ftps-deploy ftps-run ftps-start ftps-stop ftps-status ftps-ondemand

help:
	@sed -n '3,22p' Makefile

check:
	$(TOOLS) cargo fmt --all -- --check
	$(TOOLS) cargo clippy --workspace --all-targets -- -D warnings
	$(TOOLS) cargo test --workspace
	@# The hub and the self-hosted helper never reach the AWS side (ADR 0026).
	@$(TOOLS) bash ../tools/check_aws_free.sh ..

deny:
	$(TOOLS) cargo deny check licenses

fmt:
	$(TOOLS) cargo fmt --all

lint:
	$(TOOLS) cargo clippy --workspace --all-targets -- -D warnings

test:
	$(TOOLS) cargo test --workspace

# DynamoDB Local (in-memory). One instance is shared by every test run;
# tests use uniquely named tables.
ddb-local:
	@$(TOOLS) $(ROOT)/tools/lock.sh ddb bash -c '\
	  if curl -s -o /dev/null http://localhost:$(DDB_PORT); then echo "DynamoDB Local already on :$(DDB_PORT)"; exit 0; fi; \
	  test -f $$DYNAMODB_LOCAL_DIR/DynamoDBLocal.jar || { echo "no DynamoDB Local: run tools/setup.sh"; exit 1; }; \
	  (cd $$DYNAMODB_LOCAL_DIR && exec nohup java -Djava.library.path=$$DYNAMODB_LOCAL_DIR/DynamoDBLocal_lib -jar $$DYNAMODB_LOCAL_DIR/DynamoDBLocal.jar \
	    -inMemory -sharedDb -port $(DDB_PORT)) > $${TMPDIR:-/tmp}/camstead-ddb-local.log 2>&1 & \
	  for i in $$(seq 1 60); do curl -s -o /dev/null http://localhost:$(DDB_PORT) && echo "DynamoDB Local on :$(DDB_PORT)" && exit 0; sleep 0.5; done; \
	  echo "DynamoDB Local failed to start"; cat $${TMPDIR:-/tmp}/camstead-ddb-local.log; exit 1'

ddb-stop:
	-pkill -f '^java .*DynamoDBLocal.jar.*-port $(DDB_PORT)'

test-integration: ddb-local
	$(TOOLS) DYNAMODB_ENDPOINT=http://localhost:$(DDB_PORT) cargo test -p camstead-aws -p camstead-auth -p camstead-metering -p camstead-commerce -p camstead-recording -p camstead-cloud-ai -- --ignored --test-threads=4

local: ddb-local
	$(TOOLS) DYNAMODB_ENDPOINT=http://localhost:$(DDB_PORT) PORT=$(LOCAL_PORT) CAMSTEAD_DEV=1 cargo run -p camstead-local --bin camstead-cloud

# e2e: against a fresh local server on a spare port (default), or against
# a deployed env when ENV is given on the command line.
E2E_TARGET := $(if $(filter command line,$(origin ENV)),$(ENV),local)
E2E_PORT ?= 8799

e2e:
ifeq ($(E2E_TARGET),local)
	@$(MAKE) --no-print-directory ddb-local
	@$(TOOLS) cargo build -p camstead-local --bin camstead-cloud
	@$(TOOLS) bash -c '\
	  usage=$${TMPDIR:-/tmp}/camstead-e2e-relay-$$$$.json; echo "{}" > $$usage; \
	  DYNAMODB_ENDPOINT=http://localhost:$(DDB_PORT) PORT=$(E2E_PORT) TABLE_SUFFIX=e2e-$$$$ CAMSTEAD_DEV=1 RUST_LOG=warn \
	    RELAY_COTURN_URLS="turn:127.0.0.1:3478?transport=udp" RELAY_COTURN_SECRET=e2e-coturn-secret RELAY_USAGE_FILE=$$usage \
	    RECORDING_S3_ENDPOINT=memory RECORDING_S3_BUCKET=camstead-recordings-e2e \
	    $(ROOT)/target/debug/camstead-cloud > $${TMPDIR:-/tmp}/camstead-e2e-local.log 2>&1 & pid=$$!; \
	  trap "kill $$pid 2>/dev/null; rm -f $$usage" EXIT; \
	  for i in $$(seq 1 60); do curl -s -o /dev/null http://localhost:$(E2E_PORT)/health && break; sleep 0.5; done; \
	  BASE_URL=http://localhost:$(E2E_PORT) RV_URL=ws://localhost:$(E2E_PORT) E2E_TARGET=local E2E_RELAY_USAGE_FILE=$$usage \
	    cargo test -p camstead-e2e -- --ignored --test-threads=4'
else
	@$(TOOLS) BASE_URL=$$($(AWS_ENV) aws cloudformation describe-stacks --stack-name $(STACK) --region $(REGION) \
	    --query "Stacks[0].Outputs[?OutputKey=='ApiUrl'].OutputValue" --output text) \
	  RV_URL=$$($(AWS_ENV) aws cloudformation describe-stacks --stack-name $(STACK) --region $(REGION) \
	    --query "Stacks[0].Outputs[?OutputKey=='RendezvousUrl'].OutputValue" --output text) \
	  E2E_EMAIL_CODE=$$($(AWS_ENV) aws ssm get-parameter --name /camstead/$(ENV)/e2e/email_code --with-decryption \
	    --region $(REGION) --query Parameter.Value --output text) \
	  E2E_TARGET=$(ENV) cargo test -p camstead-e2e -- --ignored --test-threads=4
endif

build:
	$(TOOLS) cargo lambda build --release --compiler cargo --target aarch64-unknown-linux-musl \
	  --output-format zip $(foreach f,$(FUNCTIONS),--bin $(f))

validate:
	$(AWS_ENV) aws cloudformation validate-template --region $(REGION) --template-body file://template.yaml > /dev/null && echo "template.yaml OK"

# Never the shell's default AWS credentials (a machine's [default] profile may be
# another account's): a named profile, or a CI job's role.
define guard_aws
	@if [ -z "$(AWS_PROFILE)" ] && [ -z "$$AWS_ACCESS_KEY_ID" ] && [ -z "$$AWS_WEB_IDENTITY_TOKEN_FILE" ]; then \
	  echo "Refusing: pass AWS_PROFILE=<profile> (or run where a role's credentials are set)"; exit 1; fi
endef

define guard_prod
	@if [ "$(ENV)" = "prod" ] && [ "$(CONFIRM_PROD)" != "yes" ]; then \
	  echo "Refusing to deploy prod. Prod deploys are the owner's: CONFIRM_PROD=yes make $@ ENV=prod"; exit 1; fi
endef

# Cloud AI switched on (`ai/enabled` true) with no key under that name would
# go off in silence: stop instead. Reads names and the switch, never the key.
# A role that can't read them (GitHub's) says so and goes on.
define guard_ai_key
	@n=$$($(AWS_ENV) aws ssm describe-parameters --region $(REGION) --parameter-filters "Key=Name,Values=$(ANTHROPIC_KEY_PARAM)" \
	    --query 'length(Parameters)' --output text 2>/dev/null) || { echo "Cloud AI's key: can't check it with these credentials"; exit 0; }; \
	if [ "$$n" = "0" ] && [ "$$($(AWS_ENV) aws ssm get-parameter --region $(REGION) --name /camstead/$(ENV)/ai/enabled --query Parameter.Value --output text 2>/dev/null)" = "true" ]; then \
	  echo "Cloud AI is on in $(ENV), but $(ANTHROPIC_KEY_PARAM) isn't there: store the key (docs/SECRETS.md), or pass ANTHROPIC_KEY_PARAM=<name>."; exit 1; fi
endef

artifact-bucket:
	$(guard_aws)
	@$(AWS_ENV) aws s3api head-bucket --bucket $(ARTIFACT_BUCKET) 2>/dev/null || \
	  $(AWS_ENV) aws s3 mb s3://$(ARTIFACT_BUCKET) --region $(REGION)

# The owner, or an agent under the rule 9 exception (camstead-cloud-* only).
# The packaged template is over CloudFormation's 51,200-byte inline limit, so
# deploy reads it from the artifact bucket (the deploy roles may write there).
deploy: build artifact-bucket
	$(guard_prod)
	$(guard_ai_key)
	$(AWS_ENV) aws cloudformation package --region $(REGION) --template-file template.yaml \
	  --s3-bucket $(ARTIFACT_BUCKET) --s3-prefix $(STACK) --output-template-file target/packaged.yaml
	$(AWS_ENV) aws cloudformation deploy --region $(REGION) --stack-name $(STACK) \
	  --template-file target/packaged.yaml --capabilities CAPABILITY_IAM CAPABILITY_AUTO_EXPAND \
	  --s3-bucket $(ARTIFACT_BUCKET) --s3-prefix $(STACK) \
	  --no-fail-on-empty-changeset \
	  --parameter-overrides Environment=$(ENV) AnthropicKeyParameter=$(ANTHROPIC_KEY_PARAM) $(if $(AI_TESTERS),AiTesters=$(AI_TESTERS)) $(if $(GOOGLE_AUDIENCES),GoogleAudiences=$(GOOGLE_AUDIENCES)) \
	    $(if $(APPLE_AUDIENCES),AppleAudiences=$(APPLE_AUDIENCES)) $(if $(JWT_ISSUER),JwtIssuer=$(JWT_ISSUER)) \
	    $(if $(BROWSER_GOOGLE_CLIENT_ID),BrowserGoogleClientId=$(BROWSER_GOOGLE_CLIENT_ID)) \
	    $(if $(BROWSER_APPLE_SERVICES_ID),BrowserAppleServicesId=$(BROWSER_APPLE_SERVICES_ID)) \
	    $(if $(SES_DOMAIN),SesIdentityDomain=$(SES_DOMAIN)) $(if $(MAIL_FROM),MailFrom="$(MAIL_FROM)") \
	    $(if $(API_DOMAIN),ApiDomainName=$(API_DOMAIN) ApiCertificateArn=$(API_CERT)) \
	    $(if $(RV_DOMAIN),RendezvousDomainName=$(RV_DOMAIN) RendezvousCertificateArn=$(RV_CERT)) \
	    $(if $(HOSTED_ZONE),HostedZoneId=$(HOSTED_ZONE)) $(if $(APPLE_APP_ID),AppleAppId=$(APPLE_APP_ID)) \
	    $(if $(STRIPE_MANAGED_PAYMENTS),StripeManagedPayments=$(STRIPE_MANAGED_PAYMENTS)) \
	    $(if $(STRIPE_AUTOMATIC_TAX),StripeAutomaticTax=$(STRIPE_AUTOMATIC_TAX)) \
	    $(if $(INBOUND_RULE_SET),InboundRuleSet=$(INBOUND_RULE_SET)) \
	    $(if $(FUNCTION_BOUNDARY),FunctionBoundaryArn=$(FUNCTION_BOUNDARY))
	@$(if $(filter no,$(OUTPUTS)),,$(MAKE) --no-print-directory outputs ENV=$(ENV))

# Owner only. Creates SSM secrets that don't exist yet (never overwrites).
ssm-init:
	$(guard_aws)
	@$(TOOLS) bash infra/ssm-init.sh "$(ENV)" "$(AWS_PROFILE)" "$(REGION)"

outputs:
	@$(AWS_ENV) aws cloudformation describe-stacks --region $(REGION) --stack-name $(STACK) \
	  --query 'Stacks[0].Outputs' --output table

clean:
	$(TOOLS) cargo clean

# DNS (Terraform, infra/dns). State lives in the artifact bucket under
# terraform/; the bucket name is passed here so the account id stays out of
# git. Plan, read it, then apply that plan.
DNS_TF := $(AWS_ENV) terraform -chdir=infra/dns

dns-init: artifact-bucket
	$(DNS_TF) init -input=false -backend-config="bucket=$(ARTIFACT_BUCKET)" \
	  -backend-config="key=terraform/dns.tfstate" -backend-config="region=$(REGION)"

dns-plan: dns-init
	$(DNS_TF) plan -input=false -out=dns.tfplan

dns-apply:
	$(DNS_TF) apply -input=false dns.tfplan

dns-outputs:
	@$(DNS_TF) output

# The website's hosting (Terraform, infra/site): S3 + CloudFront for
# mycamstead.com (live: SITE_LIVE=false would take the domain records away).
SITE_TF := $(AWS_ENV) terraform -chdir=infra/site
SITE_LIVE ?= true

site-init: artifact-bucket
	$(SITE_TF) init -input=false -backend-config="bucket=$(ARTIFACT_BUCKET)" \
	  -backend-config="key=terraform/site.tfstate" -backend-config="region=$(REGION)"

site-plan: site-init
	$(SITE_TF) plan -input=false -var="live=$(SITE_LIVE)" -out=site.tfplan

site-apply:
	$(SITE_TF) apply -input=false site.tfplan

site-outputs:
	@$(SITE_TF) output

# GitHub Actions' deploy roles (Terraform, infra/github): GitHub's OIDC
# provider and one role per GitHub environment (dev, prod), each limited to
# its own camstead-cloud-<env> stack. The prod role also adds the support@
# rule to the account's active SES rule set, read here so its name stays
# out of git. Plan, read it, then apply that plan; github-outputs gives the
# role ARNs that tools/setup_github_repo.sh stores as environment secrets.
GITHUB_ENV := $(AWS_ENV)
GITHUB_TF := $(AWS_ENV) terraform -chdir=infra/github
INBOUND_RULE_SET_ACTIVE = $(shell $(AWS_ENV) aws ses describe-active-receipt-rule-set --region $(REGION) --query Metadata.Name --output text 2>/dev/null)

github-init: artifact-bucket
	$(GITHUB_TF) init -input=false -backend-config="bucket=$(ARTIFACT_BUCKET)" \
	  -backend-config="key=terraform/github.tfstate" -backend-config="region=$(REGION)"

github-plan: github-init
	@rs="$(INBOUND_RULE_SET_ACTIVE)"; [ -n "$$rs" ] && [ "$$rs" != None ] || { echo "no active SES rule set found"; exit 1; }; \
	  $(GITHUB_TF) plan -input=false -var="inbound_rule_set=$$rs" -out=github.tfplan

github-apply:
	$(GITHUB_TF) apply -input=false github.tfplan

# After github-plan: the planned policies in IAM's simulator (read-only).
github-check:
	@$(GITHUB_ENV) bash infra/github/check.sh

github-outputs:
	@$(GITHUB_TF) output -json

# The FTPS ingest for cameras without a hub (Terraform; ADR 0034): one host
# per environment at ftps[-<env>].mycamstead.com. Two kinds (FTPS_ON=ec2 or
# lightsail overrides the choice):
#  - dev: EC2 arm64 (infra/ftps; state terraform/ftps-dev.tfstate). It reads
#    its token (SSM) and binary (artifact bucket) through its role. First
#    time: ftps-ssm, ftps-deploy (uploads the binary), ftps-plan (read it),
#    ftps-apply. FTPS_INSTANCE=t4g.small sizes it (default t4g.nano).
#    On demand (infra/ftps/ondemand.py): ftps-start, then it stops itself
#    after an hour without an upload (FTPS_IDLE_MINUTES at plan time; 0
#    keeps it on); ftps-stop, ftps-status. No Elastic IP: each boot sets
#    the A record to its own address and a shutdown parks it.
#  - prod: Lightsail x86_64 (infra/ftps-lightsail; state
#    terraform/ftps-lightsail-prod.tfstate), 1 TB of transfer a month in
#    its price. No AWS credentials on it: ftps-deploy brings the token and
#    the binary over SSH (key private/aws/ftps/<env>-ssh), allowed from this
#    machine's public IP only (read at plan time; FTPS_SSH_FROM=a.b.c.d/32
#    overrides it). First time: ftps-ssm, ftps-plan (read it), ftps-apply,
#    ftps-deploy. FTPS_BUNDLE=micro_3_0 sizes it (default nano_3_0).
# Then `make deploy ENV=…` so the cloud reads SSM ftps. Prod needs
# CONFIRM_PROD=yes (the owner's OK).
FTPS_ON ?= $(if $(filter prod,$(ENV)),lightsail,ec2)
FTPS_LIGHTSAIL := $(filter lightsail,$(FTPS_ON))
FTPS_DIR := $(if $(FTPS_LIGHTSAIL),infra/ftps-lightsail,infra/ftps)
FTPS_STATE := terraform/$(if $(FTPS_LIGHTSAIL),ftps-lightsail,ftps)-$(ENV).tfstate
FTPS_TF := $(AWS_ENV) terraform -chdir=$(FTPS_DIR)
FTPS_HOST := $(if $(filter prod,$(ENV)),ftps.mycamstead.com,ftps-$(ENV).mycamstead.com)
FTPS_SECRET := $(abspath ../private/aws/ftps/$(ENV).json)
FTPS_SSH_KEY := $(abspath ../private/aws/ftps/$(ENV)-ssh)
FTPS_KNOWN_HOSTS := $(abspath ../private/aws/ftps/$(ENV)-known_hosts)
FTPS_SSH_FROM ?= $(shell curl -sf --max-time 10 https://checkip.amazonaws.com)/32
FTPS_TARGET := $(if $(FTPS_LIGHTSAIL),x86_64-unknown-linux-musl,aarch64-unknown-linux-musl)
FTPS_BIN := $(abspath ../hub/target/$(FTPS_TARGET)/release/camstead-ftps)
FTPS_CLOUD_URL ?= $(shell $(AWS_ENV) aws cloudformation describe-stacks --region $(REGION) --stack-name $(STACK) \
  --query "Stacks[0].Outputs[?OutputKey=='ApiUrl'].OutputValue" --output text 2>/dev/null)
FTPS_AWS := $(AWS_ENV) AWS_REGION=$(REGION)
FTPS_VARS_ec2 = -var="artifact_bucket=$(ARTIFACT_BUCKET)" $(if $(FTPS_INSTANCE),-var="instance_type=$(FTPS_INSTANCE)") \
  $(if $(FTPS_IDLE_MINUTES),-var="idle_stop_minutes=$(FTPS_IDLE_MINUTES)")
FTPS_EC2_ONLY = @$(if $(FTPS_LIGHTSAIL),echo "$@: $(ENV)'s FTPS host is on Lightsail and always on"; exit 1,true)
FTPS_VARS_lightsail = -var="ssh_public_key=$$(cat $(FTPS_SSH_KEY).pub)" -var='ssh_cidrs=["$(FTPS_SSH_FROM)"]' \
  $(if $(FTPS_BUNDLE),-var="bundle_id=$(FTPS_BUNDLE)")

# The server's token: made here once (64 hex characters, never printed), kept
# in private/ (gitignored) and put in SSM as {"host","port","serverToken"}.
ftps-ssm:
	$(guard_prod)
	@test -f $(FTPS_SECRET) || { mkdir -p $(dir $(FTPS_SECRET)) && umask 077 && \
	  printf '{"host":"%s","port":21,"serverToken":"%s"}' $(FTPS_HOST) "$$(openssl rand -hex 32)" > $(FTPS_SECRET) && \
	  echo "wrote $(FTPS_SECRET)"; }
	@if $(FTPS_AWS) aws ssm get-parameter --name /camstead/$(ENV)/ftps --query Parameter.Name --output text > /dev/null 2>&1; then \
	  echo "keep   /camstead/$(ENV)/ftps"; \
	else $(FTPS_AWS) aws ssm put-parameter --name /camstead/$(ENV)/ftps --type SecureString \
	  --value file://$(FTPS_SECRET) > /dev/null && echo "create /camstead/$(ENV)/ftps"; fi

# The Lightsail host's SSH key: made here once and kept in private/
# (gitignored); only its public half goes to Lightsail.
ftps-ssh-key:
	@test -f $(FTPS_SSH_KEY) || { mkdir -p $(dir $(FTPS_SSH_KEY)) && \
	  ssh-keygen -q -t ed25519 -N '' -C camstead-ftps-$(ENV) -f $(FTPS_SSH_KEY) && echo "wrote $(FTPS_SSH_KEY)"; }

ftps-init: artifact-bucket
	$(FTPS_TF) init -input=false -reconfigure -backend-config="bucket=$(ARTIFACT_BUCKET)" \
	  -backend-config="key=$(FTPS_STATE)" -backend-config="region=$(REGION)"

ftps-plan: ftps-init $(if $(FTPS_LIGHTSAIL),ftps-ssh-key)
	@test -n "$(FTPS_CLOUD_URL)" || { echo "no ApiUrl for $(STACK): pass FTPS_CLOUD_URL=https://…"; exit 1; }
	@$(if $(FTPS_LIGHTSAIL),test "$(FTPS_SSH_FROM)" != /32 || { echo "no public IP for SSH: pass FTPS_SSH_FROM=a.b.c.d/32"; exit 1; },true)
	$(FTPS_TF) plan -input=false -var="env=$(ENV)" -var="cloud_url=$(FTPS_CLOUD_URL)" $(FTPS_VARS_$(FTPS_ON)) \
	  -out=ftps-$(ENV).tfplan

ftps-apply: ftps-init
	$(guard_prod)
	$(FTPS_TF) apply -input=false ftps-$(ENV).tfplan

ftps-outputs: ftps-init
	@$(FTPS_TF) output

# Static musl (arm64 for EC2, x86_64 for Lightsail), cross-built with
# nixpkgs' gcc like the Lambdas (zig can't link aws-lc-sys: Traps); it runs
# on any Linux.
ftps-build:
	cd ../hub && CARGO_INCREMENTAL=0 cargo build --release --locked -p camstead-ftps --bin camstead-ftps --target $(FTPS_TARGET)

# Lightsail: FTPS_RESTART=1 restarts the service even when nothing changed.
ftps-deploy: ftps-build $(if $(FTPS_LIGHTSAIL),,artifact-bucket)
	$(guard_prod)
	$(FTPS_AWS) $(if $(FTPS_LIGHTSAIL),infra/ftps-lightsail/deploy.sh $(ENV) $(FTPS_BIN) $(FTPS_SECRET) $(FTPS_SSH_KEY) \
	  $(FTPS_KNOWN_HOSTS) $(if $(FTPS_RESTART),--restart),infra/ftps/deploy.sh $(ENV) $(FTPS_BIN) $(ARTIFACT_BUCKET))

# e.g. make ftps-run ENV=dev CMD='journalctl -u camstead-ftps -n 50 --no-pager'
# (CMD reaches the host's shell as written: make exports command-line values.)
ftps-run:
	@test -n "$$CMD" || { echo "CMD='…' is the command to run"; exit 1; }
	@$(FTPS_AWS) $(if $(FTPS_LIGHTSAIL),infra/ftps-lightsail/on_host.sh $(ENV) $(FTPS_SSH_KEY) $(FTPS_KNOWN_HOSTS),infra/ftps/on_host.sh $(ENV)) "$$CMD"

# The EC2 host on demand (infra/ftps/power.sh): start waits until the name
# points at it and the service runs (on a running host it restarts the idle
# clock); stop also parks the name if the host couldn't.
ftps-status:
	$(FTPS_EC2_ONLY)
	@$(FTPS_AWS) infra/ftps/power.sh $(ENV) status $(FTPS_HOST)

ftps-start ftps-stop:
	$(FTPS_EC2_ONLY)
	$(guard_prod)
	@$(FTPS_AWS) infra/ftps/power.sh $(ENV) $(@:ftps-%=%) $(FTPS_HOST)

# ondemand.py onto a running host made before 2026-10-24, or a newer
# ondemand.py onto any (setup.sh.tftpl runs only at the first boot).
ftps-ondemand: ftps-init
	$(FTPS_EC2_ONLY)
	$(guard_prod)
	@$(FTPS_AWS) infra/ftps/ondemand.sh $(ENV) "$$($(FTPS_TF) output -raw zone_id)" $(FTPS_HOST) \
	  "$$($(FTPS_TF) output -raw idle_stop_minutes)"
