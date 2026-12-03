# D-41's harness: a self-hosted OpenBench server and Spot workers that exist only while a test
# is active. README.md explains the design; `ob` drives it.

data "aws_caller_identity" "me" {}

data "aws_availability_zones" "available" {
  state = "available"
}

data "aws_ssm_parameter" "al2023_arm64" {
  name = "/aws/service/ami-amazon-linux-latest/al2023-ami-kernel-default-arm64"
}

data "aws_ssm_parameter" "al2023_x86_64" {
  name = "/aws/service/ami-amazon-linux-latest/al2023-ami-kernel-default-x86_64"
}

locals {
  project = "voyager-ob"
  bucket  = "voyager-ob-${data.aws_caller_identity.me.account_id}-${var.region}"
  azs     = slice(data.aws_availability_zones.available.names, 0, 3)
  asg     = "${local.project}-workers"
  params  = "/${local.project}"
}

# ---------------------------------------------------------------- storage

# config/ holds what the server imports (the engine, the book, OpenBench's config, the scaler);
# backups/ the nightly copy of OpenBench's SQLite database; pgns/ the DATAGEN PGN archives
# `ob pgns` hands from the server to the training machine.
resource "aws_s3_bucket" "ob" {
  bucket = local.bucket
}

resource "aws_s3_bucket_public_access_block" "ob" {
  bucket                  = aws_s3_bucket.ob.id
  block_public_acls       = true
  block_public_policy     = true
  ignore_public_acls      = true
  restrict_public_buckets = true
}

resource "aws_s3_bucket_server_side_encryption_configuration" "ob" {
  bucket = aws_s3_bucket.ob.id
  rule {
    apply_server_side_encryption_by_default {
      sse_algorithm = "AES256"
    }
  }
}

resource "aws_s3_bucket_lifecycle_configuration" "ob" {
  bucket = aws_s3_bucket.ob.id
  rule {
    id     = "expire-old-backups"
    status = "Enabled"
    filter {
      prefix = "backups/"
    }
    expiration {
      days = 30
    }
  }
  rule {
    id     = "expire-old-worker-logs"
    status = "Enabled"
    filter {
      prefix = "worker-logs/"
    }
    expiration {
      days = 14
    }
  }
  rule {
    id     = "expire-old-pgns"
    status = "Enabled"
    filter {
      prefix = "pgns/"
    }
    expiration {
      days = 14
    }
  }
}

# Everything ob-reconfigure copies to the server: the engine and book configurations, the
# scaler and its settings (scaler.json), and any engine configurations under engines/.
resource "aws_s3_object" "config" {
  for_each = setunion(
    fileset("${path.module}/openbench", "*.json"),
    fileset("${path.module}/openbench", "*.py"),
    fileset("${path.module}/openbench", "engines/*.json"),
  )
  bucket = aws_s3_bucket.ob.id
  key    = "config/${each.key}"
  source = "${path.module}/openbench/${each.key}"
  etag   = filemd5("${path.module}/openbench/${each.key}")
}

# ---------------------------------------------------------------- secrets

# The workers' OpenBench account and the admin account. Generated here, kept in Parameter Store;
# `ob password` prints the admin one.
resource "random_password" "admin" {
  length  = 24
  special = false
}

resource "random_password" "worker" {
  length  = 24
  special = false
}

resource "aws_ssm_parameter" "admin_password" {
  name  = "${local.params}/admin-password"
  type  = "SecureString"
  value = random_password.admin.result
}

resource "aws_ssm_parameter" "worker_password" {
  name  = "${local.params}/worker-password"
  type  = "SecureString"
  value = random_password.worker.result
}

# A fine-grained GitHub token, read-only on the contents of voyager-rs and nnue: the server
# reads commits through it, and the workers download zipballs and fetch nnue. Set by
# `ob set-token`, never by Terraform, so it stays out of the state file.
resource "aws_ssm_parameter" "github_token" {
  name  = "${local.params}/github-token"
  type  = "SecureString"
  value = "unset"
  lifecycle {
    ignore_changes = [value]
  }
}

# ---------------------------------------------------------------- network

resource "aws_vpc" "main" {
  cidr_block           = "10.44.0.0/16"
  enable_dns_support   = true
  enable_dns_hostnames = true
  tags                 = { Name = local.project }
}

resource "aws_internet_gateway" "main" {
  vpc_id = aws_vpc.main.id
  tags   = { Name = local.project }
}

# Public subnets: the server reaches GitHub's API and the workers download sources and
# toolchains. Nothing can connect in from the internet: no security group allows it.
resource "aws_subnet" "public" {
  count                   = length(local.azs)
  vpc_id                  = aws_vpc.main.id
  cidr_block              = cidrsubnet(aws_vpc.main.cidr_block, 4, count.index)
  availability_zone       = local.azs[count.index]
  map_public_ip_on_launch = true
  tags                    = { Name = "${local.project}-${local.azs[count.index]}" }
}

resource "aws_route_table" "public" {
  vpc_id = aws_vpc.main.id
  route {
    cidr_block = "0.0.0.0/0"
    gateway_id = aws_internet_gateway.main.id
  }
  tags = { Name = "${local.project}-public" }
}

resource "aws_route_table_association" "public" {
  count          = length(aws_subnet.public)
  subnet_id      = aws_subnet.public[count.index].id
  route_table_id = aws_route_table.public.id
}

resource "aws_vpc_endpoint" "s3" {
  vpc_id            = aws_vpc.main.id
  service_name      = "com.amazonaws.${var.region}.s3"
  vpc_endpoint_type = "Gateway"
  route_table_ids   = [aws_route_table.public.id]
}

resource "aws_security_group" "worker" {
  name        = "${local.project}-worker"
  description = "OpenBench workers: no ingress"
  vpc_id      = aws_vpc.main.id
}

resource "aws_vpc_security_group_egress_rule" "worker_all" {
  security_group_id = aws_security_group.worker.id
  cidr_ipv4         = "0.0.0.0/0"
  ip_protocol       = "-1"
}

# The web UI is reached through an SSM port-forward, which arrives from the agent on the
# instance itself, so the only ingress is the workers' port 8000.
resource "aws_security_group" "server" {
  name        = "${local.project}-server"
  description = "OpenBench server: port 8000 from the workers only"
  vpc_id      = aws_vpc.main.id
}

resource "aws_vpc_security_group_ingress_rule" "server_from_workers" {
  security_group_id            = aws_security_group.server.id
  referenced_security_group_id = aws_security_group.worker.id
  ip_protocol                  = "tcp"
  from_port                    = 8000
  to_port                      = 8000
}

resource "aws_vpc_security_group_egress_rule" "server_all" {
  security_group_id = aws_security_group.server.id
  cidr_ipv4         = "0.0.0.0/0"
  ip_protocol       = "-1"
}

# ---------------------------------------------------------------- identities

data "aws_iam_policy_document" "ec2_assume" {
  statement {
    actions = ["sts:AssumeRole"]
    principals {
      type        = "Service"
      identifiers = ["ec2.amazonaws.com"]
    }
  }
}

resource "aws_iam_role" "server" {
  name               = "${local.project}-server"
  assume_role_policy = data.aws_iam_policy_document.ec2_assume.json
}

resource "aws_iam_role_policy_attachment" "server_ssm" {
  role       = aws_iam_role.server.name
  policy_arn = "arn:aws:iam::aws:policy/AmazonSSMManagedInstanceCore"
}

resource "aws_iam_role_policy" "server" {
  name = "openbench"
  role = aws_iam_role.server.id
  policy = jsonencode({
    Version = "2012-10-17"
    Statement = [
      { Effect = "Allow", Action = ["ssm:GetParameter"], Resource = "arn:aws:ssm:${var.region}:${data.aws_caller_identity.me.account_id}:parameter${local.params}/*" },
      { Effect = "Allow", Action = ["s3:GetObject"], Resource = "${aws_s3_bucket.ob.arn}/config/*" },
      {
        Effect    = "Allow"
        Action    = ["s3:ListBucket"]
        Resource  = aws_s3_bucket.ob.arn
        Condition = { StringLike = { "s3:prefix" = ["config/*"] } }
      },
      { Effect = "Allow", Action = ["s3:PutObject"], Resource = "${aws_s3_bucket.ob.arn}/backups/*" },
      { Effect = "Allow", Action = ["s3:PutObject"], Resource = "${aws_s3_bucket.ob.arn}/pgns/*" },
      { Effect = "Allow", Action = ["autoscaling:DescribeAutoScalingGroups"], Resource = "*" },
      {
        Effect    = "Allow"
        Action    = ["autoscaling:SetDesiredCapacity"]
        Resource  = "*"
        Condition = { StringEquals = { "autoscaling:ResourceTag/project" = local.project } }
      },
      { Effect = "Allow", Action = ["sns:Publish"], Resource = aws_sns_topic.alerts.arn },
    ]
  })
}

resource "aws_iam_instance_profile" "server" {
  name = "${local.project}-server"
  role = aws_iam_role.server.name
}

resource "aws_iam_role" "worker" {
  name               = "${local.project}-worker"
  assume_role_policy = data.aws_iam_policy_document.ec2_assume.json
}

# SSM too, so a worker can be inspected with `aws ssm start-session` while it runs.
resource "aws_iam_role_policy_attachment" "worker_ssm" {
  role       = aws_iam_role.worker.name
  policy_arn = "arn:aws:iam::aws:policy/AmazonSSMManagedInstanceCore"
}

resource "aws_iam_role_policy" "worker" {
  name = "openbench"
  role = aws_iam_role.worker.id
  policy = jsonencode({
    Version = "2012-10-17"
    Statement = [
      {
        Effect = "Allow"
        Action = ["ssm:GetParameter"]
        Resource = [
          aws_ssm_parameter.worker_password.arn,
          aws_ssm_parameter.github_token.arn,
        ]
      },
      # The 3-4-5-man Syzygy tables (worker-bootstrap.sh.tftpl): read-only, that prefix only.
      { Effect = "Allow", Action = ["s3:GetObject"], Resource = "${aws_s3_bucket.ob.arn}/syzygy/*" },
      {
        Effect    = "Allow"
        Action    = ["s3:ListBucket"]
        Resource  = aws_s3_bucket.ob.arn
        Condition = { StringLike = { "s3:prefix" = ["syzygy/*"] } }
      },
      # Games that ended in an engine failure, and the client's log: write-only, that prefix only.
      { Effect = "Allow", Action = ["s3:PutObject"], Resource = "${aws_s3_bucket.ob.arn}/worker-logs/*" },
    ]
  })
}

resource "aws_iam_instance_profile" "worker" {
  name = "${local.project}-worker"
  role = aws_iam_role.worker.name
}

# ---------------------------------------------------------------- the server

resource "aws_instance" "server" {
  ami                                  = data.aws_ssm_parameter.al2023_arm64.insecure_value
  instance_type                        = var.server_type
  subnet_id                            = aws_subnet.public[0].id
  vpc_security_group_ids               = [aws_security_group.server.id]
  iam_instance_profile                 = aws_iam_instance_profile.server.name
  instance_initiated_shutdown_behavior = "stop"
  user_data = templatefile("${path.module}/server-bootstrap.sh.tftpl", {
    region        = var.region
    bucket        = aws_s3_bucket.ob.id
    params        = local.params
    asg           = local.asg
    idle_minutes  = var.idle_minutes
    openbench_ref = var.openbench_ref
  })

  metadata_options {
    http_tokens = "required"
  }

  root_block_device {
    volume_size = 16
    volume_type = "gp3"
    encrypted   = true
  }

  tags = { Name = "${local.project}-server" }

  # The database lives on this volume: a new AMI or a bootstrap edit must never replace the
  # server. Changes to the bootstrap are applied by hand (README.md).
  lifecycle {
    ignore_changes = [ami, user_data]
  }

  depends_on = [aws_s3_object.config]
}

# ---------------------------------------------------------------- the workers

locals {
  # Every Nxlarge has 4N vCPUs; scaler.py's vcpus_of is the same rule.
  worker_vcpus = { for t in var.worker_types : t => 4 * tonumber(trimsuffix(split(".", t)[1], "xlarge")) }
}

resource "aws_launch_template" "worker" {
  name                                 = "${local.project}-worker"
  image_id                             = coalesce(var.worker_image, data.aws_ssm_parameter.al2023_x86_64.insecure_value)
  instance_initiated_shutdown_behavior = "terminate"
  vpc_security_group_ids               = [aws_security_group.worker.id]
  update_default_version               = true
  user_data = base64encode(templatefile("${path.module}/worker-bootstrap.sh.tftpl", {
    region        = var.region
    server        = "http://${aws_instance.server.private_ip}:8000"
    params        = local.params
    bucket        = aws_s3_bucket.ob.id
    openbench_ref = var.openbench_ref
    setup         = file("${path.module}/worker-setup.sh")
  }))

  iam_instance_profile {
    arn = aws_iam_instance_profile.worker.arn
  }

  metadata_options {
    http_endpoint               = "enabled"
    http_tokens                 = "required"
    http_put_response_hop_limit = 1
  }

  # The toolchain, two engine builds and fastchess fit in 30 GB with room for the build cache.
  block_device_mappings {
    device_name = "/dev/xvda"
    ebs {
      volume_size           = 30
      volume_type           = "gp3"
      encrypted             = true
      delete_on_termination = true
    }
  }

  tag_specifications {
    resource_type = "instance"
    tags          = { project = local.project, Name = "${local.project}-worker" }
  }

  tag_specifications {
    resource_type = "volume"
    tags          = { project = local.project }
  }
}

resource "aws_autoscaling_group" "workers" {
  name = local.asg
  # Only var.worker_azs: Spot prices differ by zone far more than by region (`ob prices`).
  vpc_zone_identifier = [for s in aws_subnet.public : s.id if contains(var.worker_azs, s.availability_zone)]
  # Capacity is in vCPUs, the instance types' weights.
  min_size         = 0
  max_size         = var.max_vcpus
  desired_capacity = 0
  # Replacing a worker early, on a rebalance recommendation, would throw away its games for
  # nothing: let Spot interrupt it instead. Nor move workers between zones: AZRebalance terminated
  # about 49 healthy ones, mid-game, on the night of 2026-12-02.
  capacity_rebalance  = false
  suspended_processes = ["AZRebalance"]

  mixed_instances_policy {
    instances_distribution {
      on_demand_base_capacity                  = 0
      on_demand_percentage_above_base_capacity = 0
      # The deepest pools among the cheap ones. lowest-price bought the shallowest pools, where
      # workers lasted minutes: an interrupted 40/15 game is 20 minutes lost (docs/gauntlet.md).
      spot_allocation_strategy = "price-capacity-optimized"
      spot_instance_pools      = 0 # lowest-price's setting: it must be reset, or AWS rejects the group
    }
    launch_template {
      launch_template_specification {
        launch_template_id = aws_launch_template.worker.id
        version            = "$Latest"
      }
      dynamic "override" {
        for_each = var.worker_types
        content {
          instance_type     = override.value
          weighted_capacity = local.worker_vcpus[override.value]
        }
      }
    }
  }

  tag {
    key                 = "project"
    value               = local.project
    propagate_at_launch = true
  }

  # The scaler on the server owns the size.
  lifecycle {
    ignore_changes = [desired_capacity]
    precondition {
      condition     = alltrue([for az in var.worker_azs : contains(local.azs, az)])
      error_message = "Every worker_azs zone must be one of the region's first three, which have subnets: ${join(", ", local.azs)}."
    }
  }
}

# ---------------------------------------------------------------- alerts

# The scaler emails through this topic (openbench/scaler.py, send_alerts). The subscription waits for
# its confirmation link to be clicked once.
resource "aws_sns_topic" "alerts" {
  name = "${local.project}-alerts"
}

resource "aws_sns_topic_subscription" "alerts" {
  topic_arn = aws_sns_topic.alerts.arn
  protocol  = "email"
  endpoint  = var.budget_email
}

resource "aws_ssm_parameter" "alerts_topic" {
  name  = "${local.params}/alerts-topic"
  type  = "String"
  value = aws_sns_topic.alerts.arn
}

# ---------------------------------------------------------------- spending guard

# Counts everything tagged project=voyager-ob. The "project" cost allocation tag is active and
# owned by no stack (README.md, Teardown).
resource "aws_budgets_budget" "ob" {
  name         = local.project
  budget_type  = "COST"
  limit_amount = tostring(var.budget_usd)
  limit_unit   = "USD"
  time_unit    = "MONTHLY"

  cost_filter {
    name   = "TagKeyValue"
    values = ["user:project$${local.project}"]
  }

  dynamic "notification" {
    for_each = [50, 80, 100]
    content {
      comparison_operator        = "GREATER_THAN"
      threshold                  = notification.value
      threshold_type             = "PERCENTAGE"
      notification_type          = "ACTUAL"
      subscriber_email_addresses = [var.budget_email]
    }
  }

  # Forecasts warn before the month's actual spend gets there. The scaler's ledger
  # (openbench/scaler.json) is what stops the fleet; this only sends email.
  notification {
    comparison_operator        = "GREATER_THAN"
    threshold                  = 100
    threshold_type             = "PERCENTAGE"
    notification_type          = "FORECASTED"
    subscriber_email_addresses = [var.budget_email]
  }
}
