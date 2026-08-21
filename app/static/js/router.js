const Router = {
    routes: {
        '/': '/views/feed.html',
        '/login': '/views/login.html',
        '/register': '/views/register.html',
        '/library': '/views/library.html',
        '/groups': '/views/groups.html',
        '/profile': '/views/profile.html',
        '/upload': '/views/upload.html',
        '/playlist': '/views/playlist.html', // requires ?id=1
        '/group': '/views/group.html' // requires ?id=1
    },

    init() {
        window.addEventListener('popstate', () => this.handleRoute());
        
        document.body.addEventListener('click', e => {
            if (e.target.matches('[data-link]')) {
                e.preventDefault();
                this.navigate(e.target.getAttribute('href'));
            }
        });

        this.handleRoute();
    },

    navigate(path) {
        window.history.pushState(null, null, path);
        this.handleRoute();
    },

    async handleRoute() {
        const path = window.location.pathname;
        const viewUrl = this.routes[path] || this.routes['/'];
        
        try {
            const response = await fetch(viewUrl);
            const html = await response.text();
            document.getElementById('main-content').innerHTML = html;
            
            // Execute view-specific scripts
            this.executeViewScript(path);
        } catch (e) {
            console.error("Routing error:", e);
        }
    },
    
    executeViewScript(path) {
        if (path === '/' && window.FeedView) FeedView.init();
        if (path === '/library' && window.LibraryView) LibraryView.init();
        if (path === '/upload' && window.UploadView) UploadView.init();
        if (path === '/playlist' && window.PlaylistView) PlaylistView.init();
        if (path === '/groups' && window.GroupsView) GroupsView.init();
        if (path === '/group' && window.GroupView) GroupView.init();
        if (path === '/profile' && window.ProfileView) ProfileView.init();
    }
};
