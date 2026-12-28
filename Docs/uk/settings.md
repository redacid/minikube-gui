# Налаштування

Усе, що є на сторінці **Settings** у вікні й текстовому інтерфейсі, вкладка за вкладкою.

![Налаштування кластера](../images/settings.png)

## Як працюють налаштування

Береться перше з цього, що існує; вони не поєднуються:

1. файл, указаний через `--config` (`-c`)
2. `~/.config/mkctl/config.toml`, куди пише **Save**
3. вбудовані типові значення

`mkctl config` виводить чинні налаштування. Файл у поточній теці ніколи не читається сам, бо він може бути чужим, а
налаштування визначають, що запускатиметься на вашому комп'ютері.

**Коли зміна починає діяти:**

| Вкладки | Коли використовуються |
|---|---|
| Cluster, Resources, VM image and KVM, Network, Images and registries, Mounts, SSH, Startup and advanced | коли створюється кластер. Наявний лишається з тим, з чим його створили |
| Addons and host DNS, Storage classes, Access | коли ви виконуєте дію: **Apply addons**, **Apply storage classes**, **Set up DNS**, **Create admin token** |
| Application | коли ви встановлюєте `kubectl` або `minikube` |

Крапка біля поля позначає незбережену зміну. Порожнє поле означає, що вирішує minikube.

## Файл налаштувань

Це файл [TOML](https://toml.io). Його можна писати вручну; ключ, якого не існує, або неможливе значення буде відхилено з
поясненням. Пропущені поля мають типові значення.

```toml
profile = "minikube"
kubernetes_version = "1.37.3"
driver = "kvm2"
container_runtime = "containerd"
cni = "flannel"
cpus = 4
memory = "8G"
disk_gb = 40
domains = ["minikube", "shop.test"]
addons = ["default-storageclass", "storage-provisioner", "dashboard"]

[flags]
nodes = 2
extra-config = ["kubelet.max-pods=200"]

[[storage_classes]]
name = "efs-sc"
provisioner = "k8s.io/minikube-hostpath"
```

У таблицях нижче `flags.nodes` означає ключ `nodes` у розділі `[flags]`. Туди можна вписати й будь-який інший прапорець
`minikube start`, без дефісів на початку. Списки записуються як `["a", "b"]`, перемикачі — як `true` або `false`.

`mkctl` зберігає цей файл так, що читати його можете лише ви: адреси проксі іноді містять паролі.

## Cluster

Кластер.

| Поле | У файлі | Типово | Що означає |
|---|---|---|---|
| Profile name | `profile` | `minikube` | Назва кластера в minikube і `kubectl`. Інша назва — це [інший кластер](cluster.md#кілька-кластерів) |
| Kubernetes version | `kubernetes_version` | `1.37.3` | Версія Kubernetes. Вибирається зі списку опублікованих, починаючи з найстарішої, яку запускає ваш minikube. Якщо вона новіша за відомі minikube, про це скаже примітка |
| Driver | `driver` | `kvm2` | У чому працює кластер. `kvm2`, `qemu2`, `virtualbox`, `vmware` — у VM. `docker`, `podman` — у контейнері. `ssh` — на іншому комп'ютері. `none` — просто на цьому |
| Container runtime | `container_runtime` | `containerd` | Середовище контейнерів: `containerd`, `cri-o` або `docker` |
| Nodes | `flags.nodes` | 1 | Кількість нод однакового розміру. Ноди іншого розміру [додайте потім](cluster.md#додати-ноди) |
| Default namespace | `flags.namespace` | `default` | Простір імен, яким `kubectl` користується після запуску |
| High availability control plane | `flags.ha` | вимкнено | Щонайменше три керівні ноди замість однієї |
| Feature gates | `flags.feature-gates` | | Експериментальні можливості Kubernetes: `Name=true,Other=false` |
| Component options | `flags.extra-config` | | Параметри `kubelet`, `apiserver`, `scheduler` та інших: `kubelet.max-pods=200` |
| Certificate lifetime | `flags.cert-expiration` | 3 роки | Термін дії сертифікатів, наприклад `26280h0m0s` |

## Resources

Ресурси.

| Поле | У файлі | Типово | Що означає |
|---|---|---|---|
| CPUs | `cpus` | 8 | Процесори кожної ноди, яка створюється разом із кластером |
| Memory | `memory` | `16G` | Пам'ять кожної ноди: `16G` або `8192mb` |
| Disk, GB | `disk_gb` | 30 | Диск кожної ноди. Можна [збільшити потім](cluster.md#збільшити-диск) |
| Extra disks | `flags.extra-disks` | 0 | Порожні диски для VM, наприклад щоб випробувати програми для сховищ. `kvm2` і `qemu2` |
| GPUs | `flags.gpus` | | Відеокарти: `all`, `nvidia` або `amd`. Лише драйвер `docker` із середовищем `docker` |

## VM image and KVM

Образ VM і KVM.

| Поле | У файлі | Типово | Що означає |
|---|---|---|---|
| VM image | `vm_image` | `standard` | `standard` — образ minikube. `patched` — [наш, для Longhorn і KubeVirt](minikube-iso.md); завантажується і перевіряється під час створення кластера. `own` — образ із наступного поля. Рядок нижче називає образ, який отримає новий кластер |
| Own VM image | `iso_url` | | Файл або адреса, діє разом з `own`. **Open file** вибирає файл на цьому комп'ютері та вмикає `own` |
| Base image | `flags.base-image` | образ minikube | Те саме для `docker` і `podman` |
| KVM network | `flags.kvm-network` | `default` | Мережа libvirt, у якій працює VM |
| KVM connection URI | `flags.kvm-qemu-uri` | `qemu:///system` | До якого libvirt під'єднуватися |
| KVM NUMA nodes | `flags.kvm-numa-count` | 1 | Кількість імітованих вузлів NUMA, від 1 до 8 |
| QEMU firmware path | `flags.qemu-firmware-path` | знаходиться сам | Для `qemu2`, якщо прошивка лежить у незвичному місці |
| KVM GPU passthrough | `flags.kvm-gpu` | вимкнено | Експериментальна підтримка NVIDIA |
| Hide hypervisor from guest | `flags.kvm-hidden` | вимкнено | Приховати гіпервізор від VM. Потрібно деяким драйверам відеокарт |

## Network

Мережа.

| Поле | У файлі | Типово | Що означає |
|---|---|---|---|
| CNI plug-in or manifest path | `cni` | `flannel` | Мережа подів: `bridge`, `calico`, `cilium`, `flannel`, `kindnet`, `false` — без неї, або файл. NetworkPolicy діють із `calico` та `cilium` |
| Service IP range | `flags.service-cluster-ip-range` | `10.96.0.0/12` | Адреси сервісів. Не мають перетинатися з вашою мережею |
| Cluster DNS domain | `flags.dns-domain` | `cluster.local` | Внутрішні імена сервісів. Це не домени DNS комп'ютера |
| Network name | `flags.network` | | Наявна мережа, яку треба використати: для `docker`, `podman`, `kvm2` і `qemu2` |
| Static IP | `flags.static-ip` | | Постійна приватна адреса кластера. `docker` і `podman` |
| Subnet | `flags.subnet` | від `192.168.49.0` | Підмережа. `docker` і `podman` |
| Listen address | `flags.listen-address` | | На якій адресі відкривати порти. `docker` і `podman` |
| Published ports | `flags.ports` | | Відкриті порти, наприклад `8080:80`. `docker` і `podman` |
| API server port | `flags.apiserver-port` | 8443 | Порт API |
| API server certificate name | `flags.apiserver-name` | `minikubeCA` | Головне ім'я в сертифікаті |
| Extra API server names | `flags.apiserver-names` | | Додаткові імена, за якими API доступний з інших комп'ютерів |
| Extra API server IPs | `flags.apiserver-ips` | | Те саме для адрес |
| Use host DNS resolver | `flags.host-dns-resolver` | увімкнено | Лише VirtualBox |
| DNS proxy | `flags.dns-proxy` | вимкнено | Лише VirtualBox |

## Images and registries

Образи та реєстри.

| Поле | У файлі | Типово | Що означає |
|---|---|---|---|
| Image repository | `flags.image-repository` | | Звідки брати образи Kubernetes. З `auto` вибирає minikube |
| Image mirror country | `flags.image-mirror-country` | | Країна дзеркала, наприклад `cn` |
| Registry mirrors | `flags.registry-mirror` | | Дзеркала Docker Hub |
| Insecure registries | `flags.insecure-registry` | | Реєстри без чинного сертифіката: адреси або діапазони |
| Kubernetes binary mirror | `flags.binary-mirror` | | Звідки брати `kubelet` і `kubeadm` |
| CRI socket path | `flags.cri-socket` | | Шлях до сокета CRI |
| Docker environment | `flags.docker-env` | | Змінні середовища Docker, наприклад `HTTP_PROXY=http://proxy:3128` |
| Docker daemon options | `flags.docker-opt` | | Параметри служби Docker |
| Cache images | `flags.cache-images` | увімкнено | Зберігати образи Kubernetes для наступного створення |
| Use preloaded images | `flags.preload` | увімкнено | Один архів замість багатьох образів, так швидше |

## Mounts

Тека цього комп'ютера всередині кластера.

| Поле | У файлі | Типово | Що означає |
|---|---|---|---|
| Mount a host directory | `flags.mount` | вимкнено | minikube 1.38 його не враховує: досить заповнити **Mount** |
| Disable driver mounts | `flags.disable-driver-mounts` | вимкнено | Без тек, які гіпервізор відкриває сам |
| Mount | `flags.mount-string` | | `/тека/комп'ютера:/тека/у/VM` |
| Mount type | `flags.mount-type` | `9p` | Тип монтування |
| Mount user, Mount group | `flags.mount-uid`, `flags.mount-gid` | `docker` | Власник файлів у VM |
| Mount server IP, Mount server port | `flags.mount-ip`, `flags.mount-port` | знаходяться самі | Адреса й порт сервера, який віддає файли |
| 9p packet size | `flags.mount-msize` | 262144 | Розмір пакета в байтах |
| 9p version | `flags.mount-9p-version` | `9p2000.L` | Версія протоколу |
| Mount options | `flags.mount-options` | | Наприклад `cache=fscache` |
| NFS shares, NFS shares root | `flags.nfs-share`, `flags.nfs-shares-root` | | Лише для драйвера macOS, у Linux не діють |

## Addons and host DNS

Розширення та DNS комп'ютера.

| Поле | У файлі | Типово | Що означає |
|---|---|---|---|
| Addons | `addons` | [чотири розширення](components.md#розширення) | Які мають бути ввімкнені; решта вимикається. `ingress` і DNS-сервер увімкнено завжди |
| Ingress DNS | `ingress_dns` | `patched` | `patched` або `native`, дивіться [Який сервер відповідає](dns.md#який-сервер-відповідає) |
| Domains served by the cluster | `domains` | `minikube`, `local.domain` | Дивіться [Виберіть домени](dns.md#виберіть-домени) |
| metrics-server version | `metrics_server` | `latest` | Або номер, наприклад `0.8.0` |
| Install addons at start | `flags.install-addons` | увімкнено | Чи ставить розширення сам minikube під час запуску |

## Storage classes

`storage_classes` у файлі, окремий розділ `[[storage_classes]]` для кожного класу. Поля описано в розділі
[Власні класи](components.md#власні-класи); з `enabled = false` клас лишається в налаштуваннях, але не застосовується.

## Longhorn

| Налаштування | У файлі | Типово | Що означає |
|---|---|---|---|
| Install Longhorn with a new cluster | `longhorn` | вимкнено | Робить [Longhorn](components.md#longhorn) частиною створення кластера. Потрібен образ VM `patched` або власний з iSCSI |
| Longhorn version | `longhorn_version` | `1.13.1` | Число або `latest`. Типову версію випробувано з доповненими образами |
| Folder for volumes on the nodes | `longhorn_data_path` | `/data/longhorn` | У VM на диску лежить лише `/data` |
| Copies of each volume, on different nodes | `longhorn_replicas` | `1` | Від 1 до 20, але не більше, ніж нод |
| Volume after its claim is deleted | `longhorn_reclaim` | `Delete` | `Delete`, або `Retain`, щоб зберегти дані |
| Make longhorn the default class | `longhorn_default` | вимкнено | Для заявок, у яких клас не вказано. Див. [Зробити свій клас типовим](components.md#зробити-свій-клас-типовим) |

## Access

Доступ.

| Поле | У файлі | Типово | Що означає |
|---|---|---|---|
| Admin service account | `service_account` | `mkctl-admin` | Обліковий запис, для якого створюється [токен](cluster.md#токен-для-інших-програм) |
| Token lifetime | `token_duration` | `8760h` | Термін дії токена, один рік |
| Token file | `token_file` | `sa-token.txt` | У поточній теці, якщо не вказано повного шляху або шляху, що починається з `~/` |
| Embed certificates in kubeconfig | `flags.embed-certs` | вимкнено | `~/.kube/config` працюватиме, якщо скопіювати його в інше місце |
| Keep current kubectl context | `flags.keep-context` | вимкнено | Не робити новий кластер поточним |

## SSH

Лише для драйвера `ssh`, крім останнього поля.

| Поле | У файлі | Типово | Що означає |
|---|---|---|---|
| Address, User, Port | `flags.ssh-ip-address`, `flags.ssh-user`, `flags.ssh-port` | користувач `root`, порт 22 | Комп'ютер, який стане кластером |
| Key file | `flags.ssh-key` | | Файл ключа |
| Built-in SSH client | `flags.native-ssh` | увімкнено | Якщо вимкнути, використовується програма `ssh`. Допомагає, коли запуск зависає на "Waiting for SSH" |

## Startup and advanced

Запуск і додаткове.

| Поле | У файлі | Типово | Що означає |
|---|---|---|---|
| Wait for components | `flags.wait` | `apiserver,system_pods` | Що має працювати, щоб запуск вважався завершеним. Також `all` або `none` |
| Wait timeout | `flags.wait-timeout` | `6m0s` | Скільки чекати. Збільште на повільному комп'ютері |
| Auto-pause interval | `flags.auto-pause-interval` | `1m0s` | Для розширення `auto-pause` |
| VM UUID | `flags.uuid` | | Лише для драйвера macOS, у Linux не діє |
| Delete and retry on failure | `flags.delete-on-failure` | вимкнено | Якщо запуск не вдався, видалити кластер і спробувати ще раз |
| Skip safety checks | `flags.force` | вимкнено | Дозволити minikube те, про що він попереджає |
| Force systemd cgroups | `flags.force-systemd` | вимкнено | Керувати cgroup через systemd |
| Update drivers automatically | `flags.auto-update-drivers` | увімкнено | Оновлювати драйвери автоматично |
| Disable metrics reporting | `flags.disable-metrics` | вимкнено | Заощаджує трохи процесора. Тоді немає показників процесора й пам'яті |
| Disable optimizations | `flags.disable-optimizations` | вимкнено | Наприклад, два поди CoreDNS замість одного |
| Disable CoreDNS logging | `flags.disable-coredns-log` | вимкнено | Вимкнути докладний журнал CoreDNS |
| Other minikube start arguments | `extra_start_args` | | Повні аргументи з дефісами, по одному в рядку, наприклад `--no-vtx-check` |

## Assistant

Яка модель відповідає в [асистенті](assistant.md).

| Поле | У файлі | Типово | Що означає |
|---|---|---|---|
| Who answers: Claude Code, Codex, or an API | `ai_provider` | `claude` | `claude`, `codex`, `anthropic` або `openai`. Останнє — будь-який API, сумісний з OpenAI |
| Model | `ai_model` | | Порожньо: модель обирає постачальник. Для `openai` назва обов'язкова. [Виберіть зі списку](assistant.md#вибір-моделі) або введіть |
| Address of the API | `ai_url` | | Порожньо: офіційна адреса. Для власного сервера, наприклад `http://localhost:11434/v1` |
| Key of the API | `ai_key` | | Лише для `anthropic` і `openai`. Зберігається у файлі налаштувань, який можете читати лише ви; `mkctl config` його не показує |

## Application

Застосунок.

| Поле | У файлі | Типово | Що означає |
|---|---|---|---|
| Install tools into | `install_dir` | `/usr/local/bin` | Повний шлях або шлях, що починається з `~/`. Дивіться [Яка копія використовується](tools.md#яка-копія-використовується) |
| Look for new versions of mkctl at the start and every hour | `check_updates` | увімкнено | Питає в GitHub список релізів і кількість зірочок; само нічого не встановлюється. Дивіться [Оновлення](start.md#оновити-та-видалити-mkctl) |
| GitHub token, for more requests an hour | `github_token` | | Дивіться [Токен GitHub](#токен-github) |

### Токен GitHub

`mkctl` питає в GitHub списки версій і релізів. Без токена GitHub відповідає на 60 запитів за годину з однієї зовнішньої
IP-адреси, тож в офісі вони спільні на всіх. Коли запити вичерпано, `mkctl` каже про це та коли вони відновляться.

З токеном будь-якого облікового запису GitHub запитів 5000 на годину. Створіть його на сторінці
[github.com/settings/personal-access-tokens](https://github.com/settings/personal-access-tokens/new) і не давайте йому жодних
прав: усе, що читає `mkctl`, публічне. Біля поля видно, скільки запитів лишилося.

Токен зберігається у файлі налаштувань, який можете читати лише ви, і надсилається тільки на `api.github.com`. Команда
`mkctl config` його не показує.
