# demo: one prod VM and one Postgres server in their own resource group.

terraform {
  required_providers {
    azurerm = {
      source  = "hashicorp/azurerm"
      version = "~> 4.0"
    }
  }
}

variable "azure_subscription_id" {
  type = string
}

variable "postgres_password" {
  type      = string
  sensitive = true
}

locals {
  app = "demo"
  # Azure names allow hyphens but not underscores.
  slug = replace(local.app, "_", "-")
}

provider "azurerm" {
  features {}
  subscription_id = var.azure_subscription_id
}

# Mexico Central: the cheapest region where this subscription may use both B-series VMs and managed Postgres.
resource "azurerm_resource_group" "main" {
  name     = "${local.slug}-mexicocentral"
  location = "Mexico Central"
}

# --- Networking ---

resource "azurerm_virtual_network" "main" {
  name                = local.slug
  location            = azurerm_resource_group.main.location
  resource_group_name = azurerm_resource_group.main.name
  address_space       = ["10.0.0.0/16"]
}

resource "azurerm_subnet" "main" {
  name                 = local.slug
  resource_group_name  = azurerm_resource_group.main.name
  virtual_network_name = azurerm_virtual_network.main.name
  address_prefixes     = ["10.0.1.0/24"]
}

resource "azurerm_network_security_group" "main" {
  name                = local.slug
  location            = azurerm_resource_group.main.location
  resource_group_name = azurerm_resource_group.main.name

  security_rule {
    name                       = "SSH"
    priority                   = 100
    direction                  = "Inbound"
    access                     = "Allow"
    protocol                   = "Tcp"
    source_port_range          = "*"
    destination_port_range     = "22"
    source_address_prefix      = "*"
    destination_address_prefix = "*"
  }

  security_rule {
    name                       = "HTTP"
    priority                   = 110
    direction                  = "Inbound"
    access                     = "Allow"
    protocol                   = "Tcp"
    source_port_range          = "*"
    destination_port_range     = "80"
    source_address_prefix      = "*"
    destination_address_prefix = "*"
  }

  security_rule {
    name                       = "HTTPS"
    priority                   = 120
    direction                  = "Inbound"
    access                     = "Allow"
    protocol                   = "Tcp"
    source_port_range          = "*"
    destination_port_range     = "443"
    source_address_prefix      = "*"
    destination_address_prefix = "*"
  }
}

# --- Production VM ---

resource "azurerm_public_ip" "prod" {
  name                = "${local.slug}-prod"
  location            = azurerm_resource_group.main.location
  resource_group_name = azurerm_resource_group.main.name
  allocation_method   = "Static"
  sku                 = "Standard"
}

resource "azurerm_network_interface" "prod" {
  name                = "${local.slug}-prod"
  location            = azurerm_resource_group.main.location
  resource_group_name = azurerm_resource_group.main.name

  ip_configuration {
    name                          = "main"
    subnet_id                     = azurerm_subnet.main.id
    private_ip_address_allocation = "Dynamic"
    public_ip_address_id          = azurerm_public_ip.prod.id
  }
}

resource "azurerm_network_interface_security_group_association" "prod" {
  network_interface_id      = azurerm_network_interface.prod.id
  network_security_group_id = azurerm_network_security_group.main.id
}

resource "azurerm_linux_virtual_machine" "prod" {
  name                  = "${local.slug}-prod"
  location              = azurerm_resource_group.main.location
  resource_group_name   = azurerm_resource_group.main.name
  size                  = "Standard_B2ts_v2"
  admin_username        = "azureuser"
  network_interface_ids = [azurerm_network_interface.prod.id]

  admin_ssh_key {
    username   = "azureuser"
    public_key = file("~/.ssh/id_ed25519.pub")
  }

  os_disk {
    caching              = "ReadWrite"
    storage_account_type = "Standard_LRS"
  }

  source_image_reference {
    publisher = "Canonical"
    offer     = "ubuntu-24_04-lts"
    sku       = "server"
    version   = "latest"
  }

  # The websnob server requirements: docker with compose, the Postgres client tools, dbmate, and /opt/myapp.
  custom_data = base64encode(<<-EOT
    #cloud-config
    packages:
      - docker.io
      - docker-compose-v2
      - postgresql-client
    runcmd:
      - systemctl enable --now docker
      - usermod -aG docker azureuser
      - mkdir -p /opt/myapp
      - chown azureuser:azureuser /opt/myapp
      - curl -fsSL -o /usr/local/bin/dbmate https://github.com/amacneil/dbmate/releases/latest/download/dbmate-linux-amd64
      - chmod +x /usr/local/bin/dbmate
    EOT
  )
}

resource "terraform_data" "wait_for_prod" {
  triggers_replace = [azurerm_linux_virtual_machine.prod.id]
  # The security group opens SSH on the Standard public IP, so it must be attached before waiting for SSH.
  depends_on = [azurerm_linux_virtual_machine.prod, azurerm_network_interface_security_group_association.prod]

  connection {
    type        = "ssh"
    user        = "azureuser"
    host        = azurerm_public_ip.prod.ip_address
    private_key = file("~/.ssh/id_ed25519")
  }

  provisioner "remote-exec" {
    inline = ["cloud-init status --wait"]
  }
}

# --- PostgreSQL ---

resource "azurerm_postgresql_flexible_server" "prod" {
  name                   = "${local.slug}-db-mexicocentral"
  resource_group_name    = azurerm_resource_group.main.name
  location               = azurerm_resource_group.main.location
  version                = "16"
  administrator_login    = local.app
  administrator_password = var.postgres_password
  sku_name               = "B_Standard_B1ms"
  storage_mb             = 32768

  # Azure picks the zone where it has capacity; it cannot be changed afterwards.
  lifecycle {
    ignore_changes = [zone]
  }
}

resource "azurerm_postgresql_flexible_server_firewall_rule" "prod_vm" {
  name             = "allow-vm"
  server_id        = azurerm_postgresql_flexible_server.prod.id
  start_ip_address = azurerm_public_ip.prod.ip_address
  end_ip_address   = azurerm_public_ip.prod.ip_address
}

resource "azurerm_postgresql_flexible_server_database" "prod" {
  name      = "${local.app}_prod"
  server_id = azurerm_postgresql_flexible_server.prod.id
}

# --- What `websnob deploy` applies and reads ---

resource "terraform_data" "prod" {
  depends_on = [
    terraform_data.wait_for_prod,
    azurerm_postgresql_flexible_server_firewall_rule.prod_vm,
    azurerm_postgresql_flexible_server_database.prod,
  ]
}

output "prod_server_ip" {
  value = azurerm_public_ip.prod.ip_address
}

output "prod_db_host" {
  value = azurerm_postgresql_flexible_server.prod.fqdn
}
