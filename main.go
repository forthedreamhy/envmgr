package main

import (
	"context"
	"errors"
	"flag"
	"fmt"
	"log"
	"net/http"
	"os"
	"sync"

	"github.com/wailsapp/wails/v2"
	"github.com/wailsapp/wails/v2/pkg/options"
	"github.com/wailsapp/wails/v2/pkg/options/assetserver"
	"github.com/wailsapp/wails/v2/pkg/runtime"

	"github.com/forthedreamhy/envmgr/internal/mise"
	"github.com/forthedreamhy/envmgr/internal/server"
	"github.com/forthedreamhy/envmgr/internal/store"
	"github.com/forthedreamhy/envmgr/internal/tasks"
	"github.com/forthedreamhy/envmgr/internal/uv"
	"github.com/forthedreamhy/envmgr/ui"
)

type desktopApp struct {
	mu  sync.RWMutex
	ctx context.Context
}

func (a *desktopApp) startup(ctx context.Context) {
	a.mu.Lock()
	a.ctx = ctx
	a.mu.Unlock()
}

func (a *desktopApp) pickDirectory(defaultDir string) (string, error) {
	a.mu.RLock()
	ctx := a.ctx
	a.mu.RUnlock()
	if ctx == nil {
		return "", errors.New("桌面窗口尚未就绪")
	}
	return runtime.OpenDirectoryDialog(ctx, runtime.OpenDialogOptions{
		Title:            "选择项目文件夹",
		DefaultDirectory: defaultDir,
	})
}

func main() {
	webAddr := flag.String("web", "", "以本地 Web 服务模式启动（例如 :8787），不弹出原生桌面窗口")
	flag.Parse()

	client := mise.NewClient()
	uvClient := uv.NewClient()
	st := store.NewDefault()
	tm := tasks.NewManager()
	distFS := ui.DistFS()

	if *webAddr != "" {
		srv := server.New(client, uvClient, st, tm, distFS, nil)
		fmt.Printf("envmgr Web 模式已启动: http://127.0.0.1%s\n", *webAddr)
		if err := http.ListenAndServe(*webAddr, srv); err != nil {
			log.Fatalf("启动 Web 服务失败: %v", err)
		}
		return
	}

	app := &desktopApp{}
	apiHandler := server.New(client, uvClient, st, tm, nil, app.pickDirectory)

	err := wails.Run(&options.App{
		Title:     "EnvMgr — mise · uv 运行时与版本管理器",
		Width:     1280,
		Height:    820,
		MinWidth:  960,
		MinHeight: 640,
		AssetServer: &assetserver.Options{
			Assets:  distFS,
			Handler: apiHandler,
		},
		BackgroundColour: &options.RGBA{R: 15, G: 17, B: 23, A: 255},
		OnStartup:        app.startup,
	})
	if err != nil {
		fmt.Fprintf(os.Stderr, "启动 envmgr 桌面窗口失败: %v\n", err)
		os.Exit(1)
	}
}
