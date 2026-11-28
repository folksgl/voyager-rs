# D-41's SPRT on Spot instances. Nothing here runs while idle: each test is an EC2 Fleet that
# `sprt-aws launch` creates and the instance deletes when the test ends. See README.md.

data "aws_caller_identity" "me" {}

data "aws_availability_zones" "available" {
  state = "available"
}

# Amazon Linux 2023 ships the aws CLI and Python 3, all the bootstrap needs. Every binary in a
# bundle is static, so the AMI's glibc doesn't matter.
data "aws_ssm_parameter" "al2023_x86_64" {
  name = "/aws/service/ami-amazon-linux-latest/al2023-ami-kernel-default-x86_64"
}

locals {
  project = "voyager-sprt"
  bucket  = "voyager-sprt-${data.aws_caller_identity.me.account_id}-${var.region}"
  azs     = slice(data.aws_availability_zones.available.names, 0, 3)
}

# ---------------------------------------------------------------- storage

# Layout (README.md): bundles/<sha256>.tar.gz, tools/, runs/<run>/{run,launch,result}.json and
# markers, state/<run>/ (fastchess's resume state, games, logs, heartbeat).
resource "aws_s3_bucket" "sprt" {
  bucket = local.bucket
}

resource "aws_s3_bucket_public_access_block" "sprt" {
  bucket                  = aws_s3_bucket.sprt.id
  block_public_acls       = true
  block_public_policy     = true
  ignore_public_acls      = true
  restrict_public_buckets = true
}

resource "aws_s3_bucket_server_side_encryption_configuration" "sprt" {
  bucket = aws_s3_bucket.sprt.id
  rule {
    apply_server_side_encryption_by_default {
      sse_algorithm = "AES256"
    }
  }
}

# A test's games and fastchess state are bulky, and `sprt-aws pull` keeps a local copy, so they
# go after 60 days. runs/ (the record) and bundles/ (reused by content hash) are kept.
resource "aws_s3_bucket_lifecycle_configuration" "sprt" {
  bucket = aws_s3_bucket.sprt.id
  rule {
    id     = "expire-run-state"
    status = "Enabled"
    filter {
      prefix = "state/"
    }
    expiration {
      days = 60
    }
  }
  rule {
    id     = "abort-multipart"
    status = "Enabled"
    filter {}
    abort_incomplete_multipart_upload {
      days_after_initiation = 2
    }
  }
}

# ---------------------------------------------------------------- network

# Public subnets: the instance must reach the EC2 API to delete its own fleet when the test
# ends, and an interface endpoint for EC2 would cost about $22 a month just to exist. A public
# IPv4 costs $0.005/h, and only while an instance runs. Nothing can connect in: the security
# group has no ingress rule. S3 traffic still takes the free gateway endpoint.
resource "aws_vpc" "main" {
  cidr_block           = "10.43.0.0/16"
  enable_dns_support   = true
  enable_dns_hostnames = true
  tags                 = { Name = local.project }
}

resource "aws_internet_gateway" "main" {
  vpc_id = aws_vpc.main.id
  tags   = { Name = local.project }
}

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

resource "aws_security_group" "instance" {
  name        = "${local.project}-instance"
  description = "SPRT instances: no ingress; HTTPS out to S3 and the EC2 API"
  vpc_id      = aws_vpc.main.id
}

resource "aws_vpc_security_group_egress_rule" "https" {
  security_group_id = aws_security_group.instance.id
  cidr_ipv4         = "0.0.0.0/0"
  ip_protocol       = "tcp"
  from_port         = 443
  to_port           = 443
}

# ---------------------------------------------------------------- instance identity

resource "aws_iam_role" "instance" {
  name = "${local.project}-instance"
  assume_role_policy = jsonencode({
    Version   = "2012-10-17"
    Statement = [{ Effect = "Allow", Principal = { Service = "ec2.amazonaws.com" }, Action = "sts:AssumeRole" }]
  })
}

# The bucket, and ending its own test: deleting a fleet, and terminating instances, only where
# they carry this project's tag.
resource "aws_iam_role_policy" "instance" {
  name = "sprt"
  role = aws_iam_role.instance.id
  policy = jsonencode({
    Version = "2012-10-17"
    Statement = [
      { Effect = "Allow", Action = ["s3:ListBucket"], Resource = aws_s3_bucket.sprt.arn },
      { Effect = "Allow", Action = ["s3:GetObject", "s3:PutObject"], Resource = "${aws_s3_bucket.sprt.arn}/*" },
      {
        Effect    = "Allow"
        Action    = ["ec2:DeleteFleets", "ec2:TerminateInstances"]
        Resource  = "*"
        Condition = { StringEquals = { "aws:ResourceTag/project" = local.project } }
      },
      { Effect = "Allow", Action = ["ec2:DescribeFleets", "ec2:DescribeFleetInstances"], Resource = "*" },
    ]
  })
}

resource "aws_iam_instance_profile" "instance" {
  name = "${local.project}-instance"
  role = aws_iam_role.instance.name
}

resource "aws_launch_template" "instance" {
  name                                 = "${local.project}-instance"
  image_id                             = data.aws_ssm_parameter.al2023_x86_64.insecure_value
  instance_initiated_shutdown_behavior = "terminate"
  vpc_security_group_ids               = [aws_security_group.instance.id]
  update_default_version               = true
  user_data = base64encode(templatefile("${path.module}/bootstrap.sh.tftpl", {
    bucket = aws_s3_bucket.sprt.id
    region = var.region
  }))

  iam_instance_profile {
    arn = aws_iam_instance_profile.instance.arn
  }

  metadata_options {
    http_endpoint               = "enabled"
    http_tokens                 = "required"
    http_put_response_hop_limit = 1
    instance_metadata_tags      = "enabled" # the bootstrap reads its run from the run_id tag
  }

  block_device_mappings {
    device_name = "/dev/xvda"
    ebs {
      volume_size           = 8
      volume_type           = "gp3"
      encrypted             = true
      delete_on_termination = true
    }
  }

  tag_specifications {
    resource_type = "volume"
    tags          = { project = local.project }
  }
}

# ---------------------------------------------------------------- spending guard

# The budget counts only what carries project=voyager-sprt, so the cost allocation tag must be
# active. Activating it is account-wide and harmless: the training stack tags by the same key.
resource "aws_ce_cost_allocation_tag" "project" {
  tag_key = "project"
  status  = "Active"
}

resource "aws_budgets_budget" "sprt" {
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

  depends_on = [aws_ce_cost_allocation_tag.project]
}
