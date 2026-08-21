const Auth = {
    currentUser: null,

    async init() {
        const token = localStorage.getItem('token');
        if (token) {
            try {
                this.currentUser = await API.get('/users/me');
            } catch (err) {
                console.error("Session expired or invalid token");
                this.logout();
            }
        }
        this.updateUI();
    },

    async login(username, password) {
        const data = await API.login(username, password);
        localStorage.setItem('token', data.access_token);
        await this.init();
        window.Router.navigate('/');
    },

    async register(userData) {
        await API.post('/auth/register', userData);
        await this.login(userData.username, userData.password);
    },

    logout() {
        localStorage.removeItem('token');
        this.currentUser = null;
        this.updateUI();
        window.Router.navigate('/');
    },

    updateUI() {
        const authSection = document.getElementById('auth-section');
        const authRequired = document.querySelectorAll('.auth-required');
        const publisherOnly = document.querySelectorAll('.publisher-only');

        if (this.currentUser) {
            authSection.innerHTML = `
                <div style="color: var(--text-secondary); margin-bottom: 10px;">
                    Logged in as <br><strong style="color:white">${this.currentUser.username}</strong>
                </div>
                <button class="btn btn-secondary" style="width:100%" onclick="Auth.logout()">Log Out</button>
            `;
            authRequired.forEach(el => el.style.display = 'block');
            if(this.currentUser.is_publisher) {
                publisherOnly.forEach(el => el.style.display = 'block');
            } else {
                publisherOnly.forEach(el => el.style.display = 'none');
            }
        } else {
            authSection.innerHTML = `
                <a href="/login" class="btn btn-secondary" data-link style="display:block; text-align:center; margin-bottom:10px;">Log In</a>
                <a href="/register" class="btn" data-link style="display:block; text-align:center;">Sign Up</a>
            `;
            authRequired.forEach(el => el.style.display = 'none');
            publisherOnly.forEach(el => el.style.display = 'none');
        }
    }
};
